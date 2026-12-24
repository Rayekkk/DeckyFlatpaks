// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! What the user chose, what the last check found, and how the first becomes the second's list.

use std::collections::{BTreeMap, BTreeSet};

use dk::{Error, Map, Value, json};
use serde::{Deserialize, Serialize};

use crate::console::Scope;
use crate::parse::{Installed, Offer, Op, Plan, Step};

/// Hours between checks in the background; 0: only by hand.
pub const INTERVALS: [i64; 5] = [0, 6, 12, 24, 168];
const DAILY: i64 = 24;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub interval: i64,
    pub notify: bool,
    pub auto: bool,
    /// App key: its name, so that the list can show an app that is not installed any more.
    pub skipped: BTreeMap<String, String>,
    /// What else the file has, as from a later version: written back as it is.
    unknown: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            interval: DAILY,
            notify: true,
            auto: false,
            skipped: BTreeMap::new(),
            unknown: Map::new(),
        }
    }
}

impl Settings {
    /// A value that is missing, of a wrong type or out of range has its default.
    pub fn load(saved: &Value) -> Self {
        let fresh = Self::default();
        let known = fresh.saved();
        let skipped = saved["skipped"].as_object().into_iter().flatten();
        Self {
            interval: saved["interval"]
                .as_i64()
                .filter(|hours| INTERVALS.contains(hours))
                .unwrap_or(fresh.interval),
            notify: saved["notify"].as_bool().unwrap_or(fresh.notify),
            auto: saved["auto"].as_bool().unwrap_or(fresh.auto),
            skipped: skipped
                .map(|(key, name)| (key.clone(), name.as_str().unwrap_or(key).to_owned()))
                .collect(),
            unknown: saved
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(key, _)| known.get(key.as_str()).is_none())
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        }
    }

    pub fn saved(&self) -> Value {
        let mut saved = json!({
            "interval": self.interval,
            "notify": self.notify,
            "auto": self.auto,
            "skipped": self.skipped,
        });
        for (key, value) in &self.unknown {
            saved[key] = value.clone();
        }
        saved
    }

    pub fn set(&mut self, name: &str, value: &Value) -> Result<(), Error> {
        let refused = || Error::other(format!("not a setting: {name}"));
        match name {
            "interval" => {
                self.interval = value
                    .as_i64()
                    .filter(|hours| INTERVALS.contains(hours))
                    .ok_or_else(refused)?;
            }
            "notify" => self.notify = value.as_bool().ok_or_else(refused)?,
            "auto" => self.auto = value.as_bool().ok_or_else(refused)?,
            _ => return Err(refused()),
        }
        Ok(())
    }
}

/// An app with an update.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct App {
    /// `system:app/<id>/<arch>/<branch>`
    pub key: String,
    pub id: String,
    pub name: String,
    pub version: String,
    /// Empty when the source does not say, or it is another build of the same version.
    pub new_version: String,
    /// The build that is offered; empty when the source does not say.
    pub commit: String,
    /// At most this much is downloaded, with its translations and a runtime it needs for the first time.
    pub size: u64,
    pub permissions: Vec<String>,
    /// The app that replaces it.
    pub replaced: String,
    /// Held back by Flatpak itself.
    pub held: bool,
}

/// An add-on (runtime) with an update.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Addon {
    pub full_ref: String,
    pub name: String,
    pub version: String,
    pub new_version: String,
    pub commit: String,
    pub size: u64,
}

/// An installed app, for the list of apps to skip.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    pub key: String,
    pub id: String,
    pub name: String,
}

/// What a check found in one installation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    pub apps: Vec<App>,
    pub addons: Vec<Addon>,
    pub installed: Vec<Known>,
    /// The names of the add-ons Flatpak was told to hold back.
    pub held: Vec<String>,
    /// What could not be checked, and why.
    pub problems: Vec<String>,
}

/// The last checks, kept over a restart so that the panel never starts empty.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Checked {
    pub system: Found,
    pub user: Found,
    /// The last check that reached everything.
    pub checked_at: i64,
    /// The last check that got any answer: the next one is due an interval later.
    pub answered_at: i64,
    pub tried_at: i64,
    /// Why the last check failed altogether.
    pub error: String,
    /// The updates the user already heard of.
    pub notified: BTreeSet<String>,
}

impl Checked {
    pub fn found(&self, scope: Scope) -> &Found {
        match scope {
            Scope::System => &self.system,
            Scope::User => &self.user,
        }
    }

    pub fn found_mut(&mut self, scope: Scope) -> &mut Found {
        match scope {
            Scope::System => &mut self.system,
            Scope::User => &mut self.user,
        }
    }

    pub fn apps(&self) -> impl Iterator<Item = (Scope, &App)> {
        Scope::ALL
            .into_iter()
            .flat_map(|scope| self.found(scope).apps.iter().map(move |app| (scope, app)))
    }

    /// Which updates there are, so that the same ones are announced once.
    pub fn news(&self, wanted: impl Fn(&App) -> bool) -> BTreeSet<String> {
        let apps = self.apps().filter(|(_, app)| wanted(app));
        let apps = apps.map(|(_, app)| app.identity());
        let addons = Scope::ALL.into_iter().flat_map(|scope| {
            let addons = self.found(scope).addons.iter();
            addons.map(move |a| {
                let build = build(&a.commit, &a.new_version, a.size);
                format!("{}:{}@{build}", scope.as_str(), a.full_ref)
            })
        });
        apps.chain(addons).collect()
    }
}

/// What tells one update from the next one.
fn build(commit: &str, version: &str, size: u64) -> String {
    match commit.is_empty() {
        true => format!("{version} {size}"),
        false => commit.to_owned(),
    }
}

impl App {
    /// This app with this update.
    pub fn identity(&self) -> String {
        let build = build(&self.commit, &self.new_version, self.size);
        format!("{}@{build}", self.key)
    }

    /// It can be updated here at all.
    pub fn possible(&self) -> bool {
        !self.held && self.replaced.is_empty()
    }
}

pub fn app_key(scope: Scope, full_ref: &str) -> String {
    format!("{}:{full_ref}", scope.as_str())
}

/// The scope and the ref of an app's key.
pub fn parse_key(key: &str) -> Option<(Scope, &str)> {
    let (scope, full_ref) = key.split_once(':')?;
    let scope = Scope::ALL.into_iter().find(|s| s.as_str() == scope)?;
    let app = full_ref.starts_with("app/") && crate::parse::is_full_ref(full_ref);
    app.then_some((scope, full_ref))
}

/// The installed ref a step is about. The architecture is shown only when it is not the console's own.
pub fn installed_for<'a>(installed: &'a [Installed], step: &Step) -> Option<&'a Installed> {
    let same = |i: &&Installed| i.id == step.id && i.branch == step.branch;
    let arch = step.arch.as_deref().unwrap_or(std::env::consts::ARCH);
    installed
        .iter()
        .filter(same)
        .find(|i| i.arch == arch)
        .or_else(|| installed.iter().find(same).filter(|_| step.arch.is_none()))
}

/// Whether `id` is a part of `whole`, such as its translations.
fn part_of(id: &str, whole: &str) -> bool {
    id.strip_prefix(whole)
        .is_some_and(|rest| rest.starts_with('.'))
}

/// Sorts what Flatpak would do into apps and add-ons, as the user knows them.
///
/// `offers` adds versions and builds, where the source gave them. `masks`: Flatpak was told to hold something back, so an
/// app with an offer the plan leaves out is held. `unchecked` refs had no answer from their source.
pub fn assemble(
    scope: Scope,
    installed: &[Installed],
    plan: &Plan,
    offers: &[Offer],
    masks: bool,
    unchecked: &[String],
) -> Found {
    let mut found = Found::default();
    let offer = |full_ref: &str| offers.iter().find(|offer| offer.full_ref == full_ref);
    let new_version = |i: &Installed, offer: Option<&Offer>| {
        let version = offer.map(|o| o.version.clone()).unwrap_or_default();
        if version == i.version {
            String::new()
        } else {
            version
        }
    };
    let blank = |i: &Installed| {
        let full_ref = i.full_ref();
        let offer = offer(&full_ref);
        App {
            key: app_key(scope, &full_ref),
            id: i.id.clone(),
            name: i.name.clone(),
            version: i.version.clone(),
            new_version: new_version(i, offer),
            commit: offer.map(|o| o.commit.clone()).unwrap_or_default(),
            permissions: plan.permissions.get(&i.id).cloned().unwrap_or_default(),
            replaced: plan.replaced.get(&i.id).cloned().unwrap_or_default(),
            ..App::default()
        }
    };
    let apps: Vec<&Installed> = installed.iter().filter(|i| i.app).collect();
    // the app a step belongs to: itself, its part, or the one that needs this new runtime (or a part of it)
    let owner = |step: &Step| -> Option<&Installed> {
        if let Some(i) = installed_for(installed, step).filter(|i| i.app) {
            return Some(i);
        }
        if let Some(app) = apps
            .iter()
            .filter(|app| part_of(&step.id, &app.id))
            .max_by_key(|app| app.id.len())
        {
            return Some(app);
        }
        let mut needs = plan.needs.iter().filter(|_| step.op == Op::Install);
        let (app, _) =
            needs.find(|(_, runtime)| step.id == *runtime || part_of(&step.id, runtime))?;
        apps.iter().find(|i| i.id == *app).copied()
    };
    let addon = |i: &Installed, size: u64| {
        let full_ref = i.full_ref();
        let offer = offer(&full_ref);
        Addon {
            name: i.name.clone(),
            version: i.version.clone(),
            new_version: new_version(i, offer),
            commit: offer.map(|o| o.commit.clone()).unwrap_or_default(),
            size,
            full_ref,
        }
    };
    let mut parts = vec![]; // new parts of the runtimes
    for step in plan.steps.iter().filter(|step| step.op != Op::Remove) {
        if let Some(app) = owner(step) {
            let key = app_key(scope, &app.full_ref());
            let at = found.apps.iter().position(|a| a.key == key);
            let at = at.unwrap_or_else(|| {
                found.apps.push(blank(app));
                found.apps.len() - 1
            });
            found.apps[at].size = found.apps[at].size.saturating_add(step.size);
        } else if let Some(i) = installed_for(installed, step) {
            found.addons.push(addon(i, step.size));
        } else {
            parts.push(step);
        }
    }
    for step in parts {
        // It comes with its runtime, also with one that is current and only lacks it: an update of that one brings it.
        let fits = |i: &Installed| step.branch.starts_with(&i.branch);
        let whole = installed
            .iter()
            .filter(|i| !i.app && part_of(&step.id, &i.id))
            .max_by_key(|i| (fits(i), i.id.len()));
        // or with the new runtime of an app, which may use parts of another one
        let newer = plan.needs.iter().find_map(|(id, _)| {
            let key = apps.iter().find(|app| app.id == *id)?.full_ref();
            Some(app_key(scope, &key))
        });
        if !whole.is_some_and(fits)
            && let Some(app) = found
                .apps
                .iter_mut()
                .find(|a| Some(&a.key) == newer.as_ref())
        {
            app.size = app.size.saturating_add(step.size);
            continue;
        }
        let whole_ref = whole.map(Installed::full_ref);
        let mut known = found.addons.iter_mut();
        if let Some(known) = known.find(|a| Some(&a.full_ref) == whole_ref.as_ref()) {
            known.size = known.size.saturating_add(step.size);
        } else if let Some(whole) = whole {
            found.addons.push(addon(whole, step.size));
        } else if let Some(first) = found.addons.first_mut() {
            first.size = first.size.saturating_add(step.size);
        } else {
            // Flatpak does not say what wants it
            let what = &step.id;
            found.problems.push(format!(
                "{what} is missing. Update your apps in Discover in Desktop Mode to install it."
            ));
        }
    }
    if masks {
        for app in &apps {
            let full_ref = app.full_ref();
            let key = app_key(scope, &full_ref);
            if offer(&full_ref).is_some()
                && !unchecked.contains(&full_ref)
                && !found.apps.iter().any(|a| a.key == key)
            {
                found.apps.push(App {
                    held: true,
                    ..blank(app)
                });
            }
        }
        for i in installed.iter().filter(|i| !i.app) {
            let full_ref = i.full_ref();
            let planned = |s: &Step| installed_for(installed, s) == Some(i);
            if offer(&full_ref).is_some()
                && !unchecked.contains(&full_ref)
                && !plan.steps.iter().any(planned)
                && !apps.iter().any(|app| part_of(&i.id, &app.id))
            {
                found.held.push(i.name.clone());
            }
        }
    }
    let name = |name: &str| name.to_lowercase();
    found
        .apps
        .sort_by_key(|app| (name(&app.name), app.key.clone()));
    found
        .addons
        .sort_by_key(|a| (name(&a.name), a.full_ref.clone()));
    found.installed = apps
        .iter()
        .map(|i| Known {
            key: app_key(scope, &i.full_ref()),
            id: i.id.clone(),
            name: i.name.clone(),
        })
        .collect();
    found
        .installed
        .sort_by_key(|app| (name(&app.name), app.key.clone()));
    found
}

/// Joins the plans of several refs into one: a runtime two apps need is in both.
pub fn merge(plans: Vec<Plan>) -> Plan {
    let mut all = Plan::default();
    for plan in plans {
        for step in plan.steps {
            let known =
                |s: &Step| s.id == step.id && s.branch == step.branch && s.arch == step.arch;
            if !all.steps.iter().any(known) {
                all.steps.push(step);
            }
        }
        all.permissions.extend(plan.permissions);
        all.needs.extend(plan.needs);
        all.replaced.extend(plan.replaced);
        all.garbled |= plan.garbled;
    }
    all
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
