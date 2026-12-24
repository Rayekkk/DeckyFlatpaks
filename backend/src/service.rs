// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! What the panel's calls do, and the loop that checks and updates in the background. One operation runs at a time and
//! belongs to the backend: the panel only shows it, open or closed.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use dk::fs::{Json, load_json, sweep_temp, write_json};
use dk::plugin::{emit, info, warn};
use dk::rpc::ok;
use dk::update::{Channel, Config, Updates};
use dk::{Error, Value, json};
use serde::Serialize;

use crate::console::{Console, Look, NO_FLATPAK, Outcome, Scope, Watcher};
use crate::parse::{
    GARBLED, Installed, Listed, Op, Plan, Progress, explain, is_source, parse_unchecked,
};
use crate::state::{
    Checked, Found, Known, Settings, app_key, assemble, installed_for, merge, parse_key,
    unreachable,
};

/// The console has better things to do right after its start.
const FIRST: Duration = Duration::from_secs(90);
/// How often the plugin looks whether something is due. Short, because sleep stops this clock.
const TICK: Duration = Duration::from_secs(300);
const HOUR: i64 = 3600;
/// Opening the panel checks again when the last check is older.
const FRESH: i64 = 600;
/// The same for a catalogue without a source that did not answer: it may take two minutes to find that out.
const FRESH_PART: i64 = 60;
/// More results of a search than this are only counted.
const MOST_FOUND: usize = 40;

const REPOSITORY: &str = "Rayekkk/DeckyFlatpaks";
/// The folder inside the release ZIP, and the start of its name.
const FOLDER: &str = "DeckyFlatpaks";
const NO_HOME: &str = "Decky did not say where your home folder is.";
const BUSY: &str = "Something else is still running. Wait until it is done.";
const GONE: &str = "This update is not on the list any more. Check for updates again.";
const MISSING: &str = "Flatpak is not installed on this console.";

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Check,
    Update,
    Unused,
    Remove,
    /// What an app that may be installed asks for.
    Look,
    Install,
    Uninstall,
}

/// What runs now.
#[derive(Clone, Debug, Serialize)]
pub struct Job {
    pub kind: Kind,
    pub key: String,
    pub name: String,
    pub index: usize,
    pub total: usize,
    /// Of the current item; none before its download starts.
    pub percent: Option<u8>,
    pub stopping: bool,
}

impl Job {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            key: String::new(),
            name: String::new(),
            index: 0,
            total: 0,
            percent: None,
            stopping: false,
        }
    }
}

/// How an item of the last run ended.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Done {
    /// `Update`, `Install` or `Uninstall`.
    pub kind: Kind,
    pub key: String,
    pub name: String,
    pub ok: bool,
    /// Not `ok` only because of an add-on: the app itself is updated or installed.
    pub partial: bool,
    pub error: String,
    /// The app ran meanwhile: the new version starts with it the next time.
    pub restart: bool,
}

/// An add-on nothing uses.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Unused {
    pub scope: Scope,
    pub id: String,
    pub branch: String,
    pub name: String,
    pub size: u64,
}

/// The apps that can be installed, read for a search and kept for the next ones.
struct Catalog {
    at: i64,
    apps: Vec<(Scope, Listed)>,
    /// Why a part of it is missing.
    problem: String,
}

pub struct Service<C> {
    console: C,
    settings: RefCell<Settings>,
    checked: RefCell<Checked>,
    job: RefCell<Option<Job>>,
    results: RefCell<Vec<Done>>,
    unused: RefCell<Option<Vec<Unused>>>,
    catalog: RefCell<Option<Catalog>>,
    /// Key of an app: its name, as in the last results. The panel keeps those longer than the catalogue is kept.
    offered: RefCell<BTreeMap<String, String>>,
    /// For the panel's side, which may not be loaded yet.
    notices: RefCell<Vec<Value>>,
    /// Updates that ended either way or were stopped: not started by the plugin again before its next
    /// check, or for as long as it checks. With the time, because looking at the panel puts that check off.
    tried: RefCell<BTreeMap<String, i64>>,
    /// Checked since the start. A run cut short may have changed what the saved check says.
    fresh: Cell<bool>,
    /// settings.json is there but could not be read: nothing is saved over it until it can be.
    unread: Cell<bool>,
    path: PathBuf,
    cache: PathBuf,
    version: String,
    home: PathBuf,
    updates: Option<Updates>,
}

/// Holds the one place for an operation; gives it back however the operation ends.
struct Running<'a, C>(&'a Service<C>);

impl<C> Drop for Running<'_, C> {
    fn drop(&mut self) {
        self.0.job.borrow_mut().take();
        emit("changed", vec![]);
    }
}

/// Key of an entry: the new permissions the user saw for it and agreed to.
type Accepted = BTreeMap<String, Vec<String>>;

/// Agrees to a plan that asks for no more than the user agreed to.
struct Consent<'a> {
    id: &'a str,
    name: &'a str,
    /// The permissions the user agreed to; none when they were not asked.
    accepted: &'a [String],
    /// The app is not installed yet, so its permissions were shown in any case.
    new: bool,
    refused: Option<String>,
    sizes: Vec<u64>,
    percent: u8,
    report: &'a dyn Fn(u8),
}

impl Watcher for Consent<'_> {
    fn agree(&mut self, plan: &Plan) -> bool {
        let wanted: Vec<&String> = plan.permissions.values().flatten().collect();
        self.refused = if let Some(new) = plan.replaced.get(self.id) {
            Some(format!("{} is replaced by {new}.", self.name))
        } else if self.new && !installs(plan, self.id) {
            Some(explain(GARBLED))
        } else if wanted.iter().all(|w| self.accepted.contains(w)) {
            None
        } else if self.accepted.is_empty() && !self.new {
            Some("It asks for new permissions. Update it on its own page.".into())
        } else {
            Some(
                "It asks for more permissions than the list showed. Look at them and try again."
                    .into(),
            )
        };
        self.sizes = plan.steps.iter().map(|step| step.size).collect();
        if self.refused.is_none() {
            (self.report)(0);
        }
        self.refused.is_none()
    }

    fn progress(&mut self, progress: Progress) {
        let percent = overall(&self.sizes, progress);
        if percent > self.percent {
            self.percent = percent;
            (self.report)(percent);
        }
    }
}

/// The percent of the whole transaction, by what is left to download.
fn overall(sizes: &[u64], progress: Progress) -> u8 {
    let whole: u128 = sizes.iter().map(|size| u128::from(*size)).sum();
    let (done, whole) = if whole == 0 || sizes.len() != progress.of {
        let steps = 100 * (progress.step as u128 - 1) + u128::from(progress.percent);
        (steps, progress.of as u128)
    } else {
        let before: u128 = sizes[..progress.step - 1]
            .iter()
            .map(|s| u128::from(*s))
            .sum();
        let now = u128::from(sizes[progress.step - 1]) * u128::from(progress.percent);
        (100 * before + now, whole)
    };
    u8::try_from(done / whole).unwrap_or(100).min(100)
}

/// Whether the plan installs the app, and removes nothing.
fn installs(plan: &Plan, id: &str) -> bool {
    let mut steps = plan.steps.iter();
    steps.any(|s| s.id == id && s.op == Op::Install)
        && !plan.steps.iter().any(|s| s.op == Op::Remove)
}

/// Agrees to remove one app, with the parts Flatpak says go with it.
struct Removal<'a> {
    id: &'a str,
}

impl Watcher for Removal<'_> {
    fn agree(&mut self, plan: &Plan) -> bool {
        plan.steps.iter().any(|s| s.id == self.id) && plan.steps.iter().all(|s| s.op == Op::Remove)
    }
}

/// Agrees to remove exactly what the user saw.
struct Exactly {
    wanted: BTreeSet<(String, String)>,
    differs: bool,
}

impl Watcher for Exactly {
    fn agree(&mut self, plan: &Plan) -> bool {
        let steps = plan.steps.iter();
        let listed: BTreeSet<_> = steps.map(|s| (s.id.clone(), s.branch.clone())).collect();
        self.differs = listed != self.wanted || plan.steps.iter().any(|s| s.op != Op::Remove);
        !self.differs
    }
}

/// The parts of `plan` that are not in place afterwards, by their id.
fn unfinished(
    plan: &Plan,
    before: &[Installed],
    after: &[Installed],
    finished: bool,
) -> Vec<String> {
    let missing = plan.steps.iter().filter(|step| {
        let now = installed_for(after, step);
        match step.op {
            Op::Remove => false, // an add-on nothing needs any more: Flatpak takes it with the next update
            Op::Install => now.is_none(),
            Op::Update => {
                let same = now.map(|i| &i.commit) == installed_for(before, step).map(|i| &i.commit);
                // translations also "update" to the same build, when only another language is added
                now.is_none_or(|i| same && (i.app || !finished))
            }
        }
    });
    missing.map(|step| step.id.clone()).collect()
}

impl<C: Console + 'static> Service<C> {
    pub fn new(console: C, settings: &Path, data: &Path, version: String, home: &Path) -> Self {
        Self {
            console,
            settings: RefCell::default(),
            checked: RefCell::default(),
            job: RefCell::default(),
            results: RefCell::default(),
            unused: RefCell::default(),
            catalog: RefCell::default(),
            offered: RefCell::default(),
            notices: RefCell::default(),
            tried: RefCell::default(),
            fresh: Cell::new(false),
            unread: Cell::new(false),
            path: settings.join("settings.json"),
            cache: data.join("last-check.json"),
            updates: updater(home, &version),
            version,
            home: home.to_owned(),
        }
    }

    /// Takes over the settings and the last check. A run cut short leaves nothing to take over: Flatpak is asked again.
    pub fn start(&self) {
        for folder in [&self.path, &self.cache]
            .map(|path| path.parent())
            .into_iter()
            .flatten()
        {
            if folder.is_dir()
                && let Err(e) = sweep_temp(folder)
            {
                warn!("leftover files not removed: {}", e.shown());
            }
        }
        match self.load() {
            Ok(settings) => *self.settings.borrow_mut() = settings,
            Err(e) => {
                warn!("settings not read: {}", e.shown());
                self.unread.set(true);
            }
        }
        match load_json(&self.cache, json!({}), &Json::default()) {
            // only shown, and checked again before anything is done with it
            Ok(saved) => {
                *self.checked.borrow_mut() =
                    serde_json::from_value(saved.value).unwrap_or_default();
            }
            Err(e) => warn!("the last check not read: {}", e.shown()),
        }
        info!("started");
    }

    pub fn stop(&self) {
        // a running flatpak ends with the plugin (`die_with_plugin`)
        if let Some(updates) = &self.updates {
            updates.close();
        }
    }

    fn load(&self) -> Result<Settings, Error> {
        let options = Json {
            validate: Some(&dk::json::require_object),
            ..Json::default()
        };
        let loaded = load_json(&self.path, json!({}), &options)?;
        if !loaded.detail.is_empty() {
            warn!("settings: {}", loaded.detail);
        }
        Ok(Settings::load(&loaded.value))
    }

    /// Saves the settings after `change`, then keeps them: a failed save changes nothing.
    fn apply(
        &self,
        change: impl FnOnce(&mut Settings) -> Result<(), Error>,
    ) -> Result<Value, Error> {
        let mut next = if self.unread.get() {
            self.load().map_err(|e| {
                warn!("settings not read: {}", e.shown());
                Error::refusal("Settings could not be read. The existing file was kept.")
            })?
        } else {
            self.settings.borrow().clone()
        };
        change(&mut next)?;
        write_json(&self.path, &next.saved(), &Json::default()).map_err(|e| match e.errno() {
            Some(code) => {
                warn!("settings not saved: {}", e.shown());
                let why = dk::strerror(code);
                Error::refusal(format!("The change could not be saved: {why}."))
            }
            None => e,
        })?;
        *self.settings.borrow_mut() = next;
        self.unread.set(false);
        emit("changed", vec![]);
        self.answer()
    }

    fn save_check(&self) {
        let saved = json!(*self.checked.borrow());
        if let Err(e) = write_json(&self.cache, &saved, &Json::default()) {
            warn!("the last check not saved: {}", e.shown());
        }
    }

    pub fn public(&self) -> Value {
        let settings = self.settings.borrow();
        let checked = self.checked.borrow();
        let skipped = |key: &str| settings.skipped.contains_key(key);
        let all = Scope::ALL.map(|scope| (scope, checked.found(scope)));
        let twice = |id: &str| twice(&checked, id);
        let apps: Vec<Value> = checked
            .apps()
            .map(|(scope, app)| {
                json!({
                    "key": app.key, "scope": scope, "both": twice(&app.id),
                    "name": branched(checked.found(scope), &app.key, &app.id, &app.name),
                    "version": app.version, "new_version": app.new_version, "size": app.size,
                    "permissions": app.permissions, "replaced": app.replaced, "held": app.held,
                    "skipped": skipped(&app.key),
                })
            })
            .collect();
        let addons: Vec<Value> = all
            .iter()
            .filter(|(_, found)| !found.addons.is_empty())
            .map(|(scope, found)| {
                let items = found.addons.iter().map(|a| {
                    json!({"ref": a.full_ref, "name": a.name, "version": a.version,
                        "new_version": a.new_version, "size": a.size})
                });
                json!({"key": addons_key(*scope), "scope": scope, "items": items.collect::<Vec<_>>()})
            })
            .collect();
        let mut installed: BTreeMap<&str, Value> = BTreeMap::new();
        for (key, name) in &settings.skipped {
            let known = json!({"key": key, "name": name, "both": false, "skipped": true, "installed": false,
                "version": "", "size": 0,
                "scope": parse_key(key).map(|(scope, _)| scope)});
            installed.insert(key, known);
        }
        for (scope, found) in &all {
            for app in &found.installed {
                let name = branched(found, &app.key, &app.id, &app.name);
                let known = json!({"key": app.key, "name": name, "scope": scope, "both": twice(&app.id),
                    "skipped": skipped(&app.key), "installed": true, "version": app.version, "size": app.size});
                installed.insert(&app.key, known);
            }
        }
        let mut installed: Vec<Value> = installed.into_values().collect();
        installed.sort_by_key(|app| app["name"].as_str().unwrap_or_default().to_lowercase());
        let problems: Vec<&String> = all.iter().flat_map(|(_, f)| &f.problems).collect();
        let lost = |scope: Scope| checked.found(scope).unreachable.iter();
        let both = |known: &Known| {
            let same = |scope: &Scope| lost(*scope).any(|other| other.id == known.id);
            twice(&known.id) || Scope::ALL.iter().all(same)
        };
        let unreachable = Scope::ALL
            .into_iter()
            .flat_map(|scope| lost(scope).map(move |i| (scope, i)));
        let unreachable: Vec<Value> = unreachable
            .map(|(scope, i)| {
                let name = branched(checked.found(scope), &i.key, &i.id, &i.name);
                json!({"key": i.key, "name": name_in(&name, scope, both(i)), "source": i.origin})
            })
            .collect();
        let held: Vec<&String> = all.iter().flat_map(|(_, f)| &f.held).collect();
        json!({
            "version": self.version,
            "home": self.home,
            "settings": {"interval": settings.interval, "notify": settings.notify, "auto": settings.auto},
            "apps": apps,
            "addons": addons,
            "held_addons": held,
            "unreachable": unreachable,
            "installed": installed,
            "problems": problems,
            "error": checked.error,
            "checked_at": checked.checked_at,
            "tried_at": checked.tried_at,
            "now": self.console.now(),
            "job": *self.job.borrow(),
            "results": *self.results.borrow(),
            "unused": *self.unused.borrow(),
        })
    }

    fn answer(&self) -> Result<Value, Error> {
        Ok(ok(Some(self.public())))
    }

    fn begin(&self, kind: Kind) -> Result<Running<'_, C>, Error> {
        let mut job = self.job.borrow_mut();
        if job.is_some() {
            return Err(Error::refusal(BUSY));
        }
        *job = Some(Job::new(kind));
        drop(job);
        emit("changed", vec![]);
        Ok(Running(self))
    }

    fn change_job(&self, change: impl FnOnce(&mut Job)) {
        if let Some(job) = self.job.borrow_mut().as_mut() {
            change(job);
            emit("progress", vec![json!(job)]);
        }
    }

    // ---- checking ----

    /// Asks both installations again. What did not answer keeps what was known, and says so.
    async fn check_all(&self) {
        let now = self.console.now();
        let mut errors = vec![];
        let mut answers = 0;
        for scope in Scope::ALL {
            if !self.console.exists(scope) {
                *self.checked.borrow_mut().found_mut(scope) = Found::default();
                continue;
            }
            match self.check_one(scope).await {
                Ok((found, answered)) => {
                    answers += usize::from(answered);
                    *self.checked.borrow_mut().found_mut(scope) = found;
                }
                Err(e) => {
                    let why = match e.name() {
                        NO_FLATPAK => MISSING.to_owned(),
                        _ if e.is_refusal() => e.message().to_owned(),
                        _ => explain(&format!(
                            "error: {}",
                            e.message().trim_start_matches("error: ")
                        )),
                    };
                    warn!(
                        "check of the {} installation: {}",
                        scope.as_str(),
                        first_line(&e)
                    );
                    let place = match scope {
                        Scope::System => "The system's apps were not checked.",
                        Scope::User => "Your own apps were not checked.",
                    };
                    self.checked.borrow_mut().found_mut(scope).problems =
                        vec![format!("{place} {why}")];
                    errors.push(why);
                }
            }
        }
        if self.lacks_flatpak() {
            errors.push(MISSING.to_owned());
        }
        self.fresh.set(true);
        let mut checked = self.checked.borrow_mut();
        checked.tried_at = now;
        checked.error = match errors.pop() {
            Some(why) if answers == 0 => why,
            _ => String::new(),
        };
        if checked.error.is_empty() {
            checked.answered_at = now;
            if checked.system.problems.is_empty() && checked.user.problems.is_empty() {
                checked.checked_at = now;
            }
        }
        drop(checked);
        self.save_check();
    }

    /// Neither an installation nor the program: nothing that is asked would say so.
    fn lacks_flatpak(&self) -> bool {
        !Scope::ALL.iter().any(|scope| self.console.exists(*scope)) && !self.console.has_flatpak()
    }

    /// Also whether any source answered: with nothing installed, or nothing that has a working source, none was asked.
    async fn check_one(&self, scope: Scope) -> Result<(Found, bool), Error> {
        let installed = self.console.list(scope).await?;
        if installed.is_empty() {
            return Ok((Found::default(), false));
        }
        let working = self.console.sources(scope).await?;
        let mut problems = vec![];
        let mut broken = vec![];
        let whole = self.console.update(scope, &[], &mut Look).await?;
        let (plan, errors) = if whole.understood {
            (whole.plan, whole.errors)
        } else {
            let (plan, errors, failed) = self.check_apart(scope, &installed, whole).await?;
            for (name, key, why) in failed {
                problems.push(format!("{name} could not be checked. {why}"));
                broken.push(key);
            }
            (plan, errors)
        };
        let unchecked = parse_unchecked(&errors);
        let origin = |full_ref: &String| {
            let known = installed.iter().find(|i| i.full_ref() == *full_ref);
            known.map(|i| i.origin.as_str()).unwrap_or("Its source")
        };
        let mut silent: BTreeMap<&str, usize> = BTreeMap::new();
        for full_ref in &unchecked {
            *silent.entry(origin(full_ref)).or_default() += 1;
        }
        let askable: Vec<&Installed> = installed
            .iter()
            .filter(|i| working.contains(&i.origin))
            .collect();
        // shortcut: what is masked was not asked either, but Flatpak does not name it, so it counts as an answer
        if !askable.is_empty() && askable.iter().all(|i| unchecked.contains(&i.full_ref())) {
            let names: Vec<&str> = silent.into_keys().collect();
            return Err(Error::refusal(format!(
                "No answer from {}. Check the internet connection.",
                names.join(" and ")
            )));
        }
        problems.extend(silent.iter().map(|(source, count)| {
            let what = if *count == 1 {
                "1 item was"
            } else {
                &format!("{count} items were")
            };
            format!("No answer from {source}, so {what} not checked.")
        }));
        let masks = self.console.has_masks(scope).await.unwrap_or_else(|e| {
            warn!("masks not read: {}", first_line(&e));
            false
        });
        let mut offers = vec![];
        if masks || !plan.steps.is_empty() {
            let mut sources: Vec<&str> = installed.iter().map(|i| i.origin.as_str()).collect();
            sources.sort_unstable();
            sources.dedup();
            // a name that Flatpak could take for a file or an option is not asked for
            let asked = |s: &&str| working.contains(*s) && !silent.contains_key(s) && is_source(s);
            for source in sources.into_iter().filter(asked) {
                match self.console.offers(scope, source).await {
                    Ok(more) => offers.extend(more),
                    // only the new versions' names are missing then
                    Err(e) => warn!("versions of {source} not read: {}", first_line(&e)),
                }
            }
        }
        let mut found = assemble(scope, &installed, &plan, &offers, masks, &unchecked);
        // its translations alone may have an update, which would only fail with the app
        found.apps.retain(|app| !broken.contains(&app.key));
        found.problems.extend(problems);
        let mut lost = unreachable(scope, &installed, &working, &plan);
        lost.retain(|lost| !found.apps.iter().any(|app| app.key == lost.key));
        found.unreachable = lost;
        self.keep_unchecked(scope, &mut found, &installed, &unchecked);
        Ok((found, !askable.is_empty()))
    }

    /// One app Flatpak cannot plan for (its runtime is offered nowhere) stops the whole plan: asks for each app alone.
    /// Also gives the name, the key and the reason of each that failed.
    async fn check_apart(
        &self,
        scope: Scope,
        installed: &[Installed],
        whole: Outcome,
    ) -> Result<(Plan, String, Vec<(String, String, String)>), Error> {
        let mut plans = vec![];
        let mut failed = vec![];
        let mut errors = String::new();
        let addons: Vec<String> = installed
            .iter()
            .filter(|i| !i.app)
            .map(Installed::full_ref)
            .collect();
        let mut groups: Vec<(Option<&Installed>, Vec<String>)> = installed
            .iter()
            .filter(|i| i.app)
            .map(|i| (Some(i), vec![i.full_ref()]))
            .collect();
        if groups.is_empty() {
            return Err(Error::other(whole.errors));
        }
        if !addons.is_empty() {
            groups.push((None, addons));
        }
        for (app, refs) in &groups {
            let outcome = self.console.update(scope, refs, &mut Look).await?;
            if outcome.understood {
                plans.push(outcome.plan);
                errors.push_str(&outcome.errors);
            } else {
                let (name, key) = app.map_or(("Add-ons".into(), String::new()), |app| {
                    let full_ref = app.full_ref();
                    let same = installed.iter().filter(|i| i.app && i.id == app.id);
                    let name = with_branch(&app.name, &full_ref, same.count() > 1);
                    (name, app_key(scope, &full_ref))
                });
                failed.push((name, key, explain(&outcome.errors)));
            }
        }
        if plans.is_empty() {
            return Err(Error::other(whole.errors));
        }
        Ok((merge(plans), errors, failed))
    }

    /// An update that was known stays on the list while its source does not answer.
    fn keep_unchecked(
        &self,
        scope: Scope,
        found: &mut Found,
        installed: &[Installed],
        unchecked: &[String],
    ) {
        let checked = self.checked.borrow();
        let old = checked.found(scope);
        let still = |full_ref: &str, version: &str| {
            unchecked.iter().any(|r| r == full_ref)
                && installed
                    .iter()
                    .any(|i| i.full_ref() == full_ref && i.version == version)
        };
        for app in &old.apps {
            let full_ref = app.key.split_once(':').map_or("", |(_, full_ref)| full_ref);
            if still(full_ref, &app.version) && !found.apps.iter().any(|a| a.key == app.key) {
                found.apps.push(app.clone());
            }
        }
        for addon in &old.addons {
            if still(&addon.full_ref, &addon.version)
                && !found.addons.iter().any(|a| a.full_ref == addon.full_ref)
            {
                found.addons.push(addon.clone());
            }
        }
    }

    // ---- updating ----

    /// Everything "Update all" and an automatic update stand for, in order: apps, then add-ons.
    fn queue(&self, wanted: impl Fn(&crate::state::App) -> bool) -> Vec<String> {
        let (checked, settings) = (self.checked.borrow(), self.settings.borrow());
        let apps = checked.apps().map(|(_, app)| app);
        let apps =
            apps.filter(|a| a.possible() && !settings.skipped.contains_key(&a.key) && wanted(a));
        let addons = Scope::ALL
            .into_iter()
            .filter(|scope| !checked.found(*scope).addons.is_empty());
        apps.map(|app| app.key.clone())
            .chain(addons.map(addons_key))
            .collect()
    }

    /// What an entry is called, `None` once it is not on the list.
    fn name_of(&self, key: &str) -> Option<String> {
        let checked = self.checked.borrow();
        let listed = |scope: &Scope| !checked.found(*scope).addons.is_empty();
        let addons = |scope: &Scope| key == addons_key(*scope) && listed(scope);
        if let Some(scope) = Scope::ALL.into_iter().find(addons) {
            return Some(name_in("Add-ons", scope, Scope::ALL.iter().all(listed)));
        }
        checked
            .apps()
            .find(|(_, app)| app.key == key)
            .map(|(scope, app)| full_name(&checked, scope, &app.key, &app.id, &app.name))
    }

    /// What tells this update from a later one of the same entry; add-ons have one each.
    fn identities(&self, key: &str) -> Vec<String> {
        let checked = self.checked.borrow();
        if let Some((_, app)) = checked.apps().find(|(_, app)| app.key == key) {
            return vec![app.identity()];
        }
        let of_scope = |i: &String| key.split(':').next() == i.split(':').next();
        checked
            .news(|_| false)
            .into_iter()
            .filter(of_scope)
            .collect()
    }

    fn try_later(&self, identities: Vec<String>) {
        let now = self.console.now();
        let identities = identities.into_iter().map(|identity| (identity, now));
        self.tried.borrow_mut().extend(identities);
    }

    fn is_tried(&self, identity: &str) -> bool {
        let interval = self.settings.borrow().interval;
        let tried = self.tried.borrow();
        tried
            .get(identity)
            .is_some_and(|at| !self.passed(*at, interval * HOUR))
    }

    /// Updates `keys` one after another; one that fails does not stop the others. Whether any was started.
    async fn run_queue(&self, keys: &[String], accepted: &Accepted, auto: bool) -> bool {
        // now, while everything that needs telling apart is on the list
        let names: Vec<Option<String>> = keys.iter().map(|key| self.name_of(key)).collect();
        let mut started = false;
        for (index, (key, name)) in keys.iter().zip(names).enumerate() {
            if self.job.borrow().as_ref().is_some_and(|job| job.stopping) {
                // the user wants an end, so the plugin does not go on by itself either
                let rest = keys[index..].iter().flat_map(|key| self.identities(key));
                self.try_later(rest.collect());
                break;
            }
            let Some(name) = name.filter(|_| self.name_of(key).is_some()) else {
                continue;
            };
            if auto && (!self.still_wanted(key) || self.must_wait(key).await) {
                continue;
            }
            if !started {
                started = true;
                self.results.borrow_mut().clear();
            }
            self.change_job(|job| {
                job.key.clone_from(key);
                job.name.clone_from(&name);
                job.index = index + 1;
                job.total = keys.len();
                job.percent = None;
            });
            let identities = self.identities(key);
            let seen = accepted.get(key).map_or(&[][..], Vec::as_slice);
            let done = match self.update_one(key, &name, seen).await {
                Ok((restart, Some(error))) => Done {
                    kind: Kind::Update,
                    key: key.clone(),
                    name,
                    ok: false,
                    partial: true,
                    error,
                    restart,
                },
                Ok((restart, None)) => {
                    self.forget(key);
                    Done {
                        kind: Kind::Update,
                        key: key.clone(),
                        name,
                        ok: true,
                        partial: false,
                        error: String::new(),
                        restart,
                    }
                }
                Err(e) => {
                    warn!("update of {key}: {}", first_line(&e));
                    let error = words(&e);
                    Done {
                        kind: Kind::Update,
                        key: key.clone(),
                        name,
                        ok: false,
                        partial: false,
                        error,
                        restart: false,
                    }
                }
            };
            self.try_later(identities);
            self.results.borrow_mut().push(done);
            emit("changed", vec![]);
        }
        started
    }

    /// The settings may have changed since the automatic update began.
    fn still_wanted(&self, key: &str) -> bool {
        let settings = self.settings.borrow();
        settings.auto && settings.interval > 0 && !settings.skipped.contains_key(key)
    }

    /// An automatic update leaves a game and a running app alone.
    async fn must_wait(&self, key: &str) -> bool {
        if self.console.game().await {
            return true;
        }
        let Some((_, full_ref)) = parse_key(key) else {
            return false;
        };
        match self.console.running().await {
            Ok(running) => running.contains(id_of(full_ref)),
            Err(e) => {
                warn!("running apps not read: {}", first_line(&e));
                true
            }
        }
    }

    /// Updates one entry and looks whether it is really in place. The answer: its app has to be started again, and what
    /// to say when the app is updated but not all of its add-ons are.
    async fn update_one(
        &self,
        key: &str,
        name: &str,
        accepted: &[String],
    ) -> Result<(bool, Option<String>), Error> {
        let app = parse_key(key);
        let (scope, refs) = match app {
            Some((scope, full_ref)) => (scope, vec![full_ref.to_owned()]),
            None => {
                let scope = Scope::ALL
                    .into_iter()
                    .find(|scope| key == addons_key(*scope));
                let scope = scope.ok_or_else(|| Error::refusal(GONE))?;
                let checked = self.checked.borrow();
                let addons = checked.found(scope).addons.iter();
                (scope, addons.map(|a| a.full_ref.clone()).collect())
            }
        };
        let before = self.console.list(scope).await?;
        // the last check may be old: only what is still installed, and nothing but refs of this installation
        let refs: Vec<String> = refs
            .into_iter()
            .filter(|r| before.iter().any(|i| i.full_ref() == *r))
            .collect();
        if refs.is_empty() {
            return Err(Error::refusal("It is not installed any more."));
        }
        let report = |percent| self.change_job(|job| job.percent = Some(percent));
        let mut consent = Consent {
            id: app.map_or("", |(_, full_ref)| id_of(full_ref)),
            name,
            accepted,
            new: false,
            refused: None,
            sizes: vec![],
            percent: 0,
            report: &report,
        };
        let outcome = self.console.update(scope, &refs, &mut consent).await?;
        if let Some(why) = consent.refused {
            return Err(Error::refusal(why));
        }
        if !outcome.understood
            || !parse_unchecked(&outcome.errors).is_empty() && outcome.plan.steps.is_empty()
        {
            return Err(Error::other(
                match outcome.errors.contains("Treating remote fetch error") {
                    true => "error: While fetching: no answer".to_owned(),
                    false => outcome.errors,
                },
            ));
        }
        let mut errors = outcome.errors;
        let silent = parse_unchecked(&errors);
        let requested = before.iter().filter(|i| refs.contains(&i.full_ref()));
        // the rest of the plan may have been done without them
        let (silent, others): (Vec<_>, Vec<_>) =
            requested.partition(|i| silent.contains(&i.full_ref()));
        let mut left: Vec<String> = silent.into_iter().map(|i| i.id.clone()).collect();
        // Flatpak passes over what is current, but also over what has lost its source since the last check
        let planned = |i: &Installed| {
            let mut steps = outcome.plan.steps.iter();
            steps.any(|step| installed_for(&before, step) == Some(i))
        };
        let passed: Vec<_> = others.into_iter().filter(|i| !planned(i)).collect();
        let mut lost = vec![];
        if !passed.is_empty() {
            match self.console.sources(scope).await {
                Ok(working) => {
                    let gone = passed.iter().filter(|i| !working.contains(&i.origin));
                    lost.extend(gone.map(|i| i.id.clone()));
                }
                Err(e) if outcome.plan.steps.is_empty() => return Err(e),
                // the rest is done, so only these are not certain
                Err(e) => {
                    left.extend(passed.iter().map(|i| i.id.clone()));
                    let why = first_line(&e);
                    errors += &format!("\nerror: {}", why.trim_start_matches("error: "));
                }
            }
        }
        let after = self.console.list(scope).await?;
        left.extend(unfinished(&outcome.plan, &before, &after, outcome.finished));
        if !left.is_empty() || !lost.is_empty() {
            info!(
                "not in place after the update of {key}: {}",
                [left.as_slice(), &lost].concat().join(", ")
            );
            let id = app.map_or("", |(_, full_ref)| id_of(full_ref));
            let why = explain(&errors);
            let no_source = "It has no working source.";
            return Err(Error::refusal(match app {
                Some(_) if !lost.is_empty() => no_source.into(),
                Some(_) if left.iter().any(|l| l == id) => why,
                Some(_) => {
                    let why = format!("It is updated, but not all of its add-ons are. {why}");
                    let itself = outcome.plan.steps.iter().any(|step| step.id == id);
                    let restart = itself
                        && self
                            .console
                            .running()
                            .await
                            .unwrap_or_default()
                            .contains(id);
                    return Ok((restart, Some(why)));
                }
                None => {
                    let name = |id: &String| {
                        let known = before.iter().find(|i| i.id == *id);
                        known.map_or_else(|| id.clone(), |i| i.name.clone())
                    };
                    let line = |ids: &[String], why: &str| {
                        let names: BTreeSet<String> = ids.iter().map(name).collect();
                        let names: Vec<String> = names.into_iter().collect();
                        format!("Not in place: {}. {why}", names.join(", "))
                    };
                    let lines = [(&lost, no_source), (&left, &why)];
                    let lines = lines.iter().filter(|(ids, _)| !ids.is_empty());
                    let lines: Vec<String> = lines.map(|(ids, why)| line(ids, why)).collect();
                    lines.join(" ")
                }
            }));
        }
        let Some((_, full_ref)) = app else {
            return Ok((false, None));
        };
        let running = self.console.running().await.unwrap_or_default();
        let restart = !outcome.plan.steps.is_empty() && running.contains(id_of(full_ref));
        Ok((restart, None))
    }

    /// Takes an updated entry off the list.
    fn forget(&self, key: &str) {
        let mut checked = self.checked.borrow_mut();
        for scope in Scope::ALL {
            let found = checked.found_mut(scope);
            found.apps.retain(|app| app.key != key);
            if key == addons_key(scope) {
                found.addons.clear();
            }
        }
    }

    /// The whole of an update the user or the plugin started: the queue, a new check, and what to tell the user.
    async fn update_and_check(&self, keys: &[String], accepted: &Accepted, auto: bool) {
        if !self.run_queue(keys, accepted, auto).await {
            return;
        }
        self.change_job(|job| job.kind = Kind::Check);
        self.check_all().await;
        self.tell_results(Kind::Update, auto);
    }

    /// How the last run ended, for a user who does not see it.
    fn tell_results(&self, kind: Kind, auto: bool) {
        let results = self.results.borrow();
        let names = |wanted: &dyn Fn(&&Done) -> bool| -> Vec<&str> {
            results
                .iter()
                .filter(wanted)
                .map(|done| done.name.as_str())
                .collect()
        };
        let done = results.iter().filter(|done| done.ok);
        let keys: Vec<&String> = done.map(|done| &done.key).collect();
        let notice = json!({"kind": "finished", "what": kind, "auto": auto, "keys": keys, "done": names(&|d| d.ok),
            "partial": names(&|d| d.partial), "failed": names(&|d| !d.ok && !d.partial), "restart": names(&|d| d.restart)});
        info!(
            "{}: done {}, in part {}, failed {}",
            notice["what"], notice["done"], notice["partial"], notice["failed"]
        );
        drop(results);
        if !auto || self.settings.borrow().notify {
            self.tell(notice);
        }
    }

    fn tell(&self, notice: Value) {
        let mut notices = self.notices.borrow_mut();
        notices.retain(|old| old["kind"] != notice["kind"]);
        notices.push(notice);
        emit("notice", vec![]);
    }

    // ---- installing and removing apps ----

    /// Reads the catalogue unless it was read a moment ago.
    async fn read_catalog(&self) -> Result<(), Error> {
        let old = |catalog: &Catalog| {
            let whole = catalog.problem.is_empty();
            self.passed(catalog.at, if whole { FRESH } else { FRESH_PART })
        };
        if self.catalog.borrow().as_ref().is_some_and(|c| !old(c)) {
            return Ok(());
        }
        if self.lacks_flatpak() {
            return Err(Error::refusal(MISSING));
        }
        let mut apps = vec![];
        let mut failed = vec![];
        for scope in Scope::ALL {
            if !self.console.exists(scope) {
                continue;
            }
            let sources = match self.console.sources(scope).await {
                Ok(sources) => sources,
                Err(e) => {
                    failed.push((format!("the {} sources", scope.as_str()), told(e)));
                    continue;
                }
            };
            // each alone: Flatpak gives nothing at all when one of several does not answer
            for source in sources.into_iter().filter(|source| is_source(source)) {
                match self.console.catalog(scope, &source).await {
                    Ok(listed) => apps.extend(listed.into_iter().map(|app| (scope, app))),
                    Err(e) => failed.push((source, told(e))),
                }
            }
        }
        // the same one may be in both installations
        let silent: BTreeSet<&str> = failed.iter().map(|(source, _)| source.as_str()).collect();
        let silent = silent.into_iter().collect::<Vec<_>>().join(", ");
        let problem = match failed.pop() {
            Some((_, e)) if apps.is_empty() => return Err(e),
            Some((_, e)) => format!("Not searched: {silent}. {}", e.message()),
            None if apps.is_empty() => "Flatpak has no source with apps on this console.".into(),
            None => String::new(),
        };
        let at = self.console.now();
        *self.catalog.borrow_mut() = Some(Catalog { at, apps, problem });
        Ok(())
    }

    /// The apps that have every word of `text`, those named so first.
    fn matches(&self, text: &str) -> Value {
        let catalog = self.catalog.borrow();
        let (apps, problem) = catalog
            .as_ref()
            .map_or((&[][..], ""), |c| (c.apps.as_slice(), c.problem.as_str()));
        let text = text.to_lowercase();
        let words: Vec<&str> = text.split_whitespace().collect();
        let whole = words.join(" ");
        // the same app of another source or for the other installation is one result with one more place
        let mut found: BTreeMap<&str, (usize, String, &Listed, Vec<Value>)> = BTreeMap::new();
        for (scope, app) in apps {
            let name = app.name.to_lowercase();
            let description = app.description.to_lowercase();
            let id = id_of(&app.full_ref).to_lowercase();
            let has = |word: &&str| {
                name.contains(*word) || id.contains(*word) || description.contains(*word)
            };
            if !words.iter().all(has) {
                continue;
            }
            let rank = [
                name == whole,
                name.starts_with(&whole),
                words.iter().all(|word| name.contains(word)),
            ];
            let rank = rank.iter().position(|fits| *fits).unwrap_or(rank.len());
            let place = json!({"key": app_key(*scope, &app.full_ref), "scope": scope, "source": app.source});
            found
                .entry(&app.full_ref)
                .or_insert_with(|| (rank, name, app, vec![]))
                .3
                .push(place);
        }
        let mut branches: BTreeMap<&str, usize> = BTreeMap::new();
        for full_ref in found.keys() {
            *branches.entry(id_of(full_ref)).or_default() += 1;
        }
        let mut found: Vec<_> = found.into_values().collect();
        found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        let mut offered = BTreeMap::new();
        let items = found.iter().take(MOST_FOUND).map(|(_, _, app, places)| {
            let several = branches[id_of(&app.full_ref)] > 1;
            let name = with_branch(&app.name, &app.full_ref, several);
            for key in places.iter().filter_map(|place| place["key"].as_str()) {
                offered.insert(key.to_owned(), name.clone());
            }
            json!({"ref": app.full_ref, "name": name, "description": app.description,
                "version": app.version, "size": app.size, "places": places})
        });
        let items: Vec<Value> = items.collect();
        *self.offered.borrow_mut() = offered;
        json!({"items": items, "more": found.len().saturating_sub(MOST_FOUND), "problem": problem})
    }

    /// The parts of an app's key, once it is sure that it can be installed from `source`.
    async fn installable<'a>(
        &self,
        key: &'a str,
        source: &str,
    ) -> Result<(Scope, &'a str, Vec<Installed>), Error> {
        let gone = || Error::refusal("This app is not offered any more. Search again.");
        let (scope, full_ref) = parse_key(key).ok_or_else(gone)?;
        if !is_source(source) || !self.console.sources(scope).await?.contains(source) {
            return Err(gone());
        }
        let installed = self.console.list(scope).await?;
        if installed.iter().any(|i| i.full_ref() == full_ref) {
            self.take_over(scope, &installed);
            return Err(Error::refusal("It is already installed."));
        }
        Ok((scope, full_ref, installed))
    }

    fn take_over(&self, scope: Scope, installed: &[Installed]) {
        let mut checked = self.checked.borrow_mut();
        checked.found_mut(scope).take_over(scope, installed);
        drop(checked);
        self.save_check();
    }

    /// What installing would download and allow.
    async fn offer(&self, key: &str, source: &str) -> Result<Value, Error> {
        let (scope, full_ref, _) = self.installable(key, source).await?;
        let outcome = self
            .console
            .install(scope, source, full_ref, &mut Look)
            .await?;
        if !outcome.understood {
            return Err(Error::other(outcome.errors));
        }
        let (plan, id) = (outcome.plan, id_of(full_ref));
        if let Some(new) = plan.replaced.get(id) {
            return Err(Error::refusal(format!("It is replaced by {new}.")));
        }
        if !installs(&plan, id) {
            return Err(Error::refusal(explain(GARBLED)));
        }
        let permissions: Vec<&String> = plan.permissions.values().flatten().collect();
        let size = plan.steps.iter().map(|step| step.size);
        Ok(
            json!({"key": key, "source": source, "permissions": permissions,
            "size": size.fold(0, u64::saturating_add)}),
        )
    }

    /// Installs one app and looks whether it is there. The answer: what to say when not all of its add-ons are.
    async fn install_one(
        &self,
        key: &str,
        source: &str,
        name: &str,
        accepted: &[String],
    ) -> Result<Option<String>, Error> {
        let (scope, full_ref, before) = self.installable(key, source).await?;
        let report = |percent| self.change_job(|job| job.percent = Some(percent));
        let mut consent = Consent {
            id: id_of(full_ref),
            name,
            accepted,
            new: true,
            refused: None,
            sizes: vec![],
            percent: 0,
            report: &report,
        };
        let outcome = self
            .console
            .install(scope, source, full_ref, &mut consent)
            .await?;
        if let Some(why) = consent.refused {
            return Err(Error::refusal(why));
        }
        let after = self.console.list(scope).await?;
        self.take_over(scope, &after);
        if !after.iter().any(|i| i.full_ref() == full_ref) {
            return Err(Error::other(outcome.errors));
        }
        let left = unfinished(&outcome.plan, &before, &after, outcome.finished);
        Ok((!left.is_empty()).then(|| {
            info!("not in place with {key}: {}", left.join(", "));
            let why = explain(&outcome.errors);
            format!("It is installed, but not all of its add-ons are. {why}")
        }))
    }

    async fn uninstall_one(&self, key: &str) -> Result<Option<String>, Error> {
        let gone = || Error::refusal("It is not installed any more.");
        let (scope, full_ref) = parse_key(key).ok_or_else(gone)?;
        let before = self.console.list(scope).await?;
        if !before.iter().any(|i| i.full_ref() == full_ref) {
            self.take_over(scope, &before);
            return Err(gone());
        }
        // Flatpak would take it away from under a running app without a word
        if self.console.running().await?.contains(id_of(full_ref)) {
            return Err(Error::refusal("It is open. Close it and try again."));
        }
        let mut removal = Removal {
            id: id_of(full_ref),
        };
        let outcome = self
            .console
            .uninstall(scope, full_ref, &mut removal)
            .await?;
        let after = self.console.list(scope).await?;
        self.take_over(scope, &after);
        match after.iter().any(|i| i.full_ref() == full_ref) {
            true => Err(Error::other(outcome.errors)),
            false => Ok(None),
        }
    }

    /// Runs `work` for one app and keeps how it ended, as an update does.
    async fn run_one(
        &self,
        kind: Kind,
        key: String,
        name: String,
        work: impl Future<Output = Result<Option<String>, Error>>,
    ) {
        self.results.borrow_mut().clear();
        self.change_job(|job| {
            job.key.clone_from(&key);
            job.name.clone_from(&name);
            (job.index, job.total) = (1, 1);
        });
        let ended = work.await;
        if let Err(e) = &ended {
            warn!("{} of {key}: {}", json!(kind), first_line(e));
        }
        let partial = matches!(ended, Ok(Some(_)));
        let changed = ended.is_ok();
        let done = Done {
            kind,
            key,
            name,
            ok: matches!(ended, Ok(None)),
            partial,
            error: ended.map_or_else(|e| words(&e), Option::unwrap_or_default),
            restart: false,
        };
        self.results.borrow_mut().push(done);
        self.tell_results(kind, false);
        // Its runtime may have been updated with it, and what was said of an app that is gone is over.
        if changed && self.console.online() {
            self.change_job(|job| *job = Job::new(Kind::Check));
            emit("changed", vec![]);
            self.check_all().await;
        }
    }

    // ---- in the background ----

    pub async fn background(&self) {
        tokio::time::sleep(FIRST).await;
        loop {
            // a panic must not end the checks for good
            if let Err(e) = dk::caught_async(self.tick()).await {
                warn!("background: {e}");
            }
            tokio::time::sleep(TICK).await;
        }
    }

    /// `seconds` have passed since `at`; also when the clock was set back.
    fn passed(&self, at: i64, seconds: i64) -> bool {
        let age = self.console.now() - at;
        age >= seconds || age < -HOUR
    }

    /// Whether an automatic update would take this app: never one that asks for something new.
    fn automatic(&self, app: &crate::state::App) -> bool {
        app.permissions.is_empty() && !self.is_tried(&app.identity())
    }

    fn automatic_queue(&self) -> Vec<String> {
        let mut queue = self.queue(|app| self.automatic(app));
        queue.retain(|key| {
            parse_key(key).is_some() || !self.identities(key).iter().all(|i| self.is_tried(i))
        });
        queue
    }

    /// Not every automatic update waits for its app to be closed.
    async fn any_ready(&self) -> bool {
        for key in self.automatic_queue() {
            if !self.must_wait(&key).await {
                return true;
            }
        }
        false
    }

    async fn tick(&self) -> Result<(), Error> {
        let kept = self.catalog.borrow().as_ref().map(|catalog| catalog.at);
        if kept.is_some_and(|at| self.passed(at, FRESH)) {
            self.catalog.take();
        }
        let (interval, auto) = {
            let settings = self.settings.borrow();
            (settings.interval, settings.auto && settings.interval > 0)
        };
        let due = {
            let checked = self.checked.borrow();
            interval > 0
                && self.passed(checked.answered_at, interval * HOUR)
                && self.passed(checked.tried_at, HOUR)
        };
        let waiting = auto && !self.automatic_queue().is_empty();
        if !(due || waiting)
            || self.job.borrow().is_some()
            || !self.console.online()
            || self.console.game().await
            || !due && !self.any_ready().await
        {
            return Ok(());
        }
        let Ok(_running) = self.begin(Kind::Check) else {
            return Ok(());
        };
        if due {
            self.check_all().await;
            self.tried.borrow_mut().clear();
            self.announce();
        }
        if !auto || !self.checked.borrow().error.is_empty() {
            return Ok(());
        }
        let queue = self.automatic_queue();
        if !queue.is_empty() {
            self.change_job(|job| job.kind = Kind::Update);
            self.update_and_check(&queue, &Accepted::new(), true).await;
        }
        Ok(())
    }

    /// Tells the user once about each update; with automatic updates only about those that wait for them.
    fn announce(&self) {
        let settings = self.settings.borrow();
        if !settings.notify || settings.interval == 0 {
            return;
        }
        let auto = settings.auto;
        let (names, addons, news) = {
            let checked = self.checked.borrow();
            let wanted = |app: &crate::state::App| {
                let mine = !settings.skipped.contains_key(&app.key) && !app.held;
                mine && (!auto || !app.permissions.is_empty() || !app.replaced.is_empty())
            };
            let mut news = checked.news(wanted);
            if auto {
                news.retain(|identity| identity.contains(":app/"));
            }
            if news.is_subset(&checked.notified) {
                return;
            }
            let fresh = |identity: &String| !checked.notified.contains(identity);
            let apps = checked.apps();
            let apps = apps.filter(|(_, app)| wanted(app) && fresh(&app.identity()));
            let name = |(scope, app): (Scope, &crate::state::App)| {
                full_name(&checked, scope, &app.key, &app.id, &app.name)
            };
            let names: Vec<String> = apps.map(name).collect();
            let addons = news
                .iter()
                .filter(|i| i.contains(":runtime/") && fresh(i))
                .count();
            (names, addons, news)
        };
        self.tell(json!({"kind": "available", "apps": names, "addons": addons, "news": news}));
    }

    // ---- unused add-ons ----

    async fn look_for_unused(&self) -> Result<(), Error> {
        if self.lacks_flatpak() {
            return Err(Error::new(NO_FLATPAK, "flatpak is not installed"));
        }
        let mut unused = vec![];
        for scope in Scope::ALL
            .into_iter()
            .filter(|scope| self.console.exists(*scope))
        {
            let outcome = self.console.remove_unused(scope, &mut Look).await?;
            if !outcome.understood {
                return Err(Error::other(outcome.errors));
            }
            let installed = self.console.list(scope).await?;
            unused.extend(outcome.plan.steps.iter().map(|step| {
                let known = installed_for(&installed, step);
                Unused {
                    scope,
                    id: step.id.clone(),
                    branch: step.branch.clone(),
                    name: known.map_or_else(|| step.id.clone(), |i| i.name.clone()),
                    size: known.map_or(0, |i| i.size),
                }
            }));
        }
        *self.unused.borrow_mut() = Some(unused);
        Ok(())
    }

    /// Removes the listed add-ons, only while Flatpak's own list is still the same.
    async fn remove_listed(&self) -> Result<(usize, u64), Error> {
        let listed = self.unused.borrow().clone().unwrap_or_default();
        let (mut count, mut size) = (0, 0);
        for scope in Scope::ALL {
            let mine: Vec<&Unused> = listed.iter().filter(|u| u.scope == scope).collect();
            if mine.is_empty() {
                continue;
            }
            let wanted = mine
                .iter()
                .map(|u| (u.id.clone(), u.branch.clone()))
                .collect();
            let mut exactly = Exactly {
                wanted,
                differs: false,
            };
            let outcome = self.console.remove_unused(scope, &mut exactly).await?;
            let after = self.console.list(scope).await?;
            let gone = |u: &&&Unused| !after.iter().any(|i| i.id == u.id && i.branch == u.branch);
            for unused in mine.iter().filter(gone) {
                count += 1;
                size += unused.size;
            }
            if exactly.differs || !outcome.understood {
                return Err(Error::refusal("The list has changed. Look at it again."));
            }
            if !mine.iter().all(|u| gone(&u)) {
                return Err(Error::refusal(format!(
                    "Not everything was removed. {}",
                    explain(&outcome.errors)
                )));
            }
        }
        Ok((count, size))
    }

    // ---- the panel's calls ----

    pub async fn get_state(self: Rc<Self>, (): ()) -> Result<Value, Error> {
        self.answer()
    }

    /// `soft`: the panel was opened; checks only when the last check is not fresh.
    pub async fn check(self: Rc<Self>, (soft,): (bool,)) -> Result<Value, Error> {
        let running = self.job.borrow().as_ref().map(|job| job.kind);
        let old = !self.fresh.get() || self.passed(self.checked.borrow().tried_at, FRESH);
        if soft && (running.is_some() || !old) {
            return self.answer();
        }
        if running == Some(Kind::Check) {
            return self.answer();
        }
        self.clone().spawn(Kind::Check, move |me| async move {
            if !soft {
                me.results.borrow_mut().clear();
            }
            me.check_all().await;
            if !soft {
                me.tried.borrow_mut().clear();
            }
            // the panel may be closed by now; one that is open takes the notice and shows no notification
            me.announce();
        })
    }

    /// Runs `work` as the one operation, after the answer to the panel.
    fn spawn<F: Future<Output = ()>>(
        self: Rc<Self>,
        kind: Kind,
        work: impl FnOnce(Rc<Self>) -> F + 'static,
    ) -> Result<Value, Error> {
        std::mem::forget(self.begin(kind)?); // the task below gives the place back
        let answer = self.answer();
        tokio::task::spawn_local(async move {
            let _running = Running(&self);
            work(self.clone()).await;
        });
        answer
    }

    /// `keys`: entries of the list. `accepted`: what the user agreed to, as it was on the screen then: a check may have
    /// found more since.
    pub async fn update(
        self: Rc<Self>,
        (keys, accepted): (Vec<String>, Option<Accepted>),
    ) -> Result<Value, Error> {
        let accepted = accepted.unwrap_or_default();
        if keys.is_empty()
            || keys.iter().any(|key| self.name_of(key).is_none())
            || accepted.keys().any(|key| !keys.contains(key))
        {
            return Err(Error::refusal(GONE));
        }
        self.clone().spawn(Kind::Update, move |me| async move {
            me.update_and_check(&keys, &accepted, false).await;
        })
    }

    /// Ends the queue after the item that runs now.
    pub async fn stop_queue(self: Rc<Self>, (): ()) -> Result<Value, Error> {
        self.change_job(|job| job.stopping = true);
        self.answer()
    }

    pub async fn set_option(
        self: Rc<Self>,
        (name, value): (String, Value),
    ) -> Result<Value, Error> {
        self.apply(|settings| settings.set(&name, &value))
    }

    pub async fn set_skipped(self: Rc<Self>, (key, on): (String, bool)) -> Result<Value, Error> {
        let name = {
            let checked = self.checked.borrow();
            let mut known = Scope::ALL
                .into_iter()
                .flat_map(|scope| &checked.found(scope).installed);
            known.find(|app| app.key == key).map(|app| app.name.clone())
        };
        self.apply(|settings| {
            if on {
                let name =
                    name.ok_or_else(|| Error::refusal("This app is not installed any more."))?;
                settings.skipped.insert(key, name);
            } else {
                settings.skipped.remove(&key);
            }
            Ok(())
        })
    }

    /// The apps that can be installed and fit `text`.
    pub async fn search(self: Rc<Self>, (text,): (String,)) -> Result<Value, Error> {
        if text.trim().is_empty() || text.len() > 200 {
            return Err(Error::refusal("Type a name or a few words."));
        }
        self.read_catalog().await?;
        let mut answer = self.answer()?;
        answer["found"] = self.matches(&text);
        Ok(answer)
    }

    /// `key`: the app and the installation it would go to.
    pub async fn look_at(self: Rc<Self>, (key, source): (String, String)) -> Result<Value, Error> {
        let offer = {
            let _running = self.begin(Kind::Look)?;
            self.offer(&key, &source).await.map_err(told)?
        };
        let mut answer = self.answer()?;
        answer["offer"] = offer;
        Ok(answer)
    }

    /// `accepted`: the permissions that were on the screen.
    pub async fn install(
        self: Rc<Self>,
        (key, source, accepted): (String, String, Vec<String>),
    ) -> Result<Value, Error> {
        let name = self.offered.borrow().get(&key).cloned();
        let id = parse_key(&key).map_or("", |(_, full_ref)| id_of(full_ref));
        let name = name.unwrap_or_else(|| id.to_owned());
        self.clone().spawn(Kind::Install, move |me| async move {
            let work = me.install_one(&key, &source, &name, &accepted);
            me.run_one(Kind::Install, key.clone(), name.clone(), work)
                .await;
        })
    }

    pub async fn uninstall(self: Rc<Self>, (key,): (String,)) -> Result<Value, Error> {
        let name = {
            let checked = self.checked.borrow();
            let mut known = Scope::ALL.into_iter().flat_map(|scope| {
                checked
                    .found(scope)
                    .installed
                    .iter()
                    .map(move |i| (scope, i))
            });
            let app = known.find(|(_, app)| app.key == key);
            app.map(|(scope, app)| full_name(&checked, scope, &app.key, &app.id, &app.name))
        };
        let name = name.ok_or_else(|| Error::refusal("It is not installed any more."))?;
        self.clone().spawn(Kind::Uninstall, move |me| async move {
            let work = me.uninstall_one(&key);
            me.run_one(Kind::Uninstall, key.clone(), name, work).await;
        })
    }

    pub async fn find_unused(self: Rc<Self>, (): ()) -> Result<Value, Error> {
        {
            let _running = self.begin(Kind::Unused)?;
            self.look_for_unused().await.map_err(told)?;
        }
        self.answer()
    }

    /// `keys`: what the user saw, as `scope:id/branch`.
    pub async fn remove_unused(self: Rc<Self>, (keys,): (Vec<String>,)) -> Result<Value, Error> {
        let listed: Vec<String> = {
            let unused = self.unused.borrow();
            let unused = unused.iter().flatten();
            unused
                .map(|u| format!("{}:{}/{}", u.scope.as_str(), u.id, u.branch))
                .collect()
        };
        if keys.is_empty() || listed != keys {
            return Err(Error::refusal("The list has changed. Look at it again."));
        }
        let removed = {
            let _running = self.begin(Kind::Remove)?;
            let removed = self.remove_listed().await.map_err(told);
            self.look_for_unused().await.map_err(told)?;
            removed?
        };
        info!("removed {} unused add-ons", removed.0);
        let mut answer = self.answer()?;
        answer["removed"] = json!(removed.0);
        answer["freed"] = json!(removed.1);
        Ok(answer)
    }

    /// What the user has not been told yet. Only now it counts as told: the panel's side may load long after the backend.
    pub async fn take_notices(self: Rc<Self>, (): ()) -> Result<Value, Error> {
        let notices = self.notices.take();
        for notice in &notices {
            if let Some(news) = notice["news"].as_array() {
                let news = news
                    .iter()
                    .filter_map(|i| i.as_str().map(str::to_owned))
                    .collect();
                self.checked.borrow_mut().notified = news;
                self.save_check();
            }
        }
        Ok(ok(Some(json!(notices))))
    }

    fn updates(&self) -> Result<&Updates, Error> {
        self.updates.as_ref().ok_or_else(|| Error::refusal(NO_HOME))
    }

    pub async fn updates_check(self: Rc<Self>, (channel,): (Channel,)) -> Result<Value, Error> {
        Ok(self.updates()?.check_in(channel, true).await)
    }

    pub async fn updates_download(
        self: Rc<Self>,
        (version, channel): (String, Channel),
    ) -> Result<Value, Error> {
        Ok(self.updates()?.download_from(channel, &version).await)
    }
}

fn addons_key(scope: Scope) -> String {
    app_key(scope, "addons")
}

/// The same app in both installations is two entries that need telling apart.
fn twice(checked: &Checked, id: &str) -> bool {
    let in_scope = |scope: &Scope| checked.found(*scope).installed.iter().any(|i| i.id == id);
    Scope::ALL.iter().all(in_scope)
}

fn name_in(name: &str, scope: Scope, twice: bool) -> String {
    match twice {
        true => format!("{name} ({})", scope.as_str()),
        false => name.to_owned(),
    }
}

/// Two branches of one app in one installation are two entries as well.
fn branched(found: &Found, key: &str, id: &str, name: &str) -> String {
    let mut others = found.installed.iter();
    with_branch(name, key, others.any(|i| i.id == id && i.key != key))
}

fn with_branch(name: &str, full_ref: &str, several: bool) -> String {
    match full_ref.rsplit('/').next().filter(|_| several) {
        Some(branch) => format!("{name} ({branch})"),
        None => name.to_owned(),
    }
}

fn full_name(checked: &Checked, scope: Scope, key: &str, id: &str, name: &str) -> String {
    let name = branched(checked.found(scope), key, id, name);
    name_in(&name, scope, twice(checked, id))
}

/// The id in `app/<id>/<arch>/<branch>`.
fn id_of(full_ref: &str) -> &str {
    full_ref.split('/').nth(1).unwrap_or_default()
}

/// For the log: Flatpak's messages can be long.
fn first_line(e: &Error) -> String {
    let message = e.message();
    let mut lines = message
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let telling = lines
        .clone()
        .find(|line| line.to_lowercase().contains("error:"));
    crate::parse::clean(telling.or(lines.next()).unwrap_or("no reason given"))
}

/// An error of Flatpak in words for the user.
fn words(e: &Error) -> String {
    match e.name() {
        NO_FLATPAK => MISSING.to_owned(),
        _ if e.is_refusal() => e.message().to_owned(),
        _ => explain(e.message()),
    }
}

/// The same as a refusal for the panel; what was not expected is logged.
fn told(e: Error) -> Error {
    if e.is_refusal() {
        return e;
    }
    if e.name() != NO_FLATPAK {
        warn!("{}", first_line(&e));
    }
    Error::refusal(words(&e))
}

/// The plugin's own updater; without a home folder there is nowhere to save a download.
fn updater(home: &Path, version: &str) -> Option<Updates> {
    if !home.is_absolute() {
        return None;
    }
    let mut config = Config::new(REPOSITORY, FOLDER, "Decky Flatpaks", version, home);
    config.package_name = Some("deckyflatpaks".into());
    config.flags = Some(vec!["root".into()]);
    Some(Updates::new(config))
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
