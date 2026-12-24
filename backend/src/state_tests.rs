// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

use proptest::prelude::*;

use super::*;
use crate::parse::parse_plan;

const ARCH: &str = std::env::consts::ARCH;

fn installed(app: bool, id: &str, branch: &str, commit: &str) -> Installed {
    Installed {
        app,
        id: id.into(),
        arch: ARCH.into(),
        branch: branch.into(),
        name: id.rsplit('.').next().unwrap().into(),
        version: "1.0".into(),
        commit: commit.into(),
        origin: "lab".into(),
        size: 5,
    }
}

fn offer(i: &Installed, version: &str) -> Offer {
    Offer {
        full_ref: i.full_ref(),
        version: version.into(),
        commit: "new".into(),
    }
}

fn row(id: &str, branch: &str, op: char, mb: u32) -> String {
    let source = match op {
        'r' => String::new(),
        _ => format!("\tlab\t< {mb}\u{a0}MB"),
    };
    format!(" 1.\t   \t{id}\t{branch}\t{op}{source}\n")
}

#[test]
fn everything_downloaded_belongs_to_an_app_or_an_addon() {
    let one = installed(true, "io.x.One", "stable", "a");
    let two = installed(true, "io.x.Two", "stable", "a");
    let mesa = installed(false, "io.x.Mesa", "1", "a");
    let all = [
        one.clone(),
        installed(false, "io.x.One.Locale", "stable", "a"),
        two.clone(),
        mesa.clone(),
    ];
    let rows = [
        row("io.x.One.Locale", "stable", 'u', 1),
        row("io.x.Base.Locale", "2", 'i', 2),
        row("io.x.Base", "2", 'i', 30),
        row("io.x.Mesa", "1", 'u', 100),
        row("io.x.Two", "stable", 'u', 4),
        row("io.x.Old", "1", 'r', 0),
    ];
    let rows = rows.iter().enumerate();
    let rows: String = rows
        .map(|(at, row)| row.replacen("1.", &format!("{}.", at + 1), 1))
        .collect();
    let text = format!(
        "Required runtime for io.x.Two/{ARCH}/stable (runtime/io.x.Base/{ARCH}/2) found in remote lab\n{rows}"
    );
    let offers = [offer(&two, "2.0"), offer(&mesa, "1.0")];
    let found = assemble(Scope::User, &all, &parse_plan(&text), &offers, false, &[]);
    let apps: Vec<_> = found
        .apps
        .iter()
        .map(|a| (a.name.as_str(), a.new_version.as_str(), a.size))
        .collect();
    // only translations changed for One; Two brings the runtime it needs
    assert_eq!(apps, [("One", "", 1_000_000), ("Two", "2.0", 36_000_000)]);
    assert_eq!(found.apps[1].commit, "new");
    assert_eq!(
        found.apps[1].key,
        format!("user:app/io.x.Two/{ARCH}/stable")
    );
    assert_eq!(found.addons.len(), 1);
    // another build of the same version is not "1.0 → 1.0"
    assert_eq!(
        (found.addons[0].new_version.as_str(), found.addons[0].size),
        ("", 100_000_000)
    );
    assert_eq!(found.installed.len(), 2);
}

#[test]
fn a_new_runtime_belongs_to_the_app_that_needs_it() {
    let all = ["io.x.One", "io.x.Two"].map(|id| installed(true, id, "stable", "a"));
    let need = |app: &str, runtime: &str| {
        format!(
            "Required runtime for {app}/{ARCH}/stable (runtime/{runtime}/{ARCH}/2) found in remote lab\n"
        )
    };
    let rows = [
        row("io.x.One", "stable", 'u', 1),
        row("io.x.Two", "stable", 'u', 2),
        row("io.x.Base", "2", 'i', 10),
        row("io.x.Kit", "2", 'i', 20),
        row("io.x.Kit.Locale", "2", 'i', 40),
    ];
    let mut text = need("io.x.One", "io.x.Base") + &need("io.x.Two", "io.x.Kit");
    for (at, row) in rows.iter().enumerate() {
        text += &row.replacen("1.", &format!("{}.", at + 1), 1);
    }
    let found = assemble(Scope::User, &all, &parse_plan(&text), &[], false, &[]);
    let sizes: Vec<_> = found.apps.iter().map(|app| app.size).collect();
    assert_eq!(sizes, [11_000_000, 62_000_000]);
}

#[test]
fn a_part_belongs_to_the_branch_of_its_app() {
    let beta = installed(true, "io.x.One", "beta", "a");
    let stable = installed(true, "io.x.One", "stable", "a");
    let longer = installed(true, "io.x.One.Two", "stable", "a");
    let mut other = beta.clone();
    other.arch = "i386".into();
    let owner = |all: &[Installed], id: &str| {
        let plan = parse_plan(&row(id, "beta", 'u', 1));
        let apps = assemble(Scope::User, all, &plan, &[], false, &[]).apps;
        assert_eq!(apps.len(), 1);
        apps[0].key.clone()
    };
    let key = |i: &Installed| app_key(Scope::User, &i.full_ref());
    for all in [
        [beta.clone(), other.clone(), stable.clone()],
        [stable.clone(), other, beta.clone()],
    ] {
        assert_eq!(owner(&all, "io.x.One.Locale"), key(&beta));
    }
    // the longest id comes first
    let all = [longer.clone(), beta, stable];
    assert_eq!(owner(&all, "io.x.One.Two.Locale"), key(&longer));
}

#[test]
fn a_held_back_app_is_told_apart_from_an_unchecked_one() {
    let one = installed(true, "io.x.One", "stable", "a");
    let two = installed(true, "io.x.Two", "stable", "a");
    let offers = [offer(&one, "2.0"), offer(&two, "2.0")];
    let all = [one, two.clone()];
    let plan = Plan::default();
    let unchecked = [two.full_ref()];
    let found = assemble(Scope::System, &all, &plan, &offers, true, &unchecked);
    assert_eq!(found.apps.len(), 1);
    assert!(found.apps[0].held && !found.apps[0].possible() && found.apps[0].name == "One");
    let found = assemble(Scope::System, &all, &plan, &offers, false, &unchecked);
    assert!(found.apps.is_empty());
}

#[test]
fn a_held_back_addon_is_named() {
    let gl = installed(false, "io.x.GL", "1", "a");
    let mesa = installed(false, "io.x.Mesa", "1", "a");
    let offers = [offer(&gl, "2.0"), offer(&mesa, "2.0")];
    let plan = parse_plan(&row("io.x.Mesa", "1", 'u', 1));
    let found = assemble(Scope::System, &[gl, mesa], &plan, &offers, true, &[]);
    assert_eq!(found.held, ["GL"]);
}

#[test]
fn a_part_of_a_runtime_that_is_not_here_is_not_lost() {
    let app = installed(true, "io.k.App", "stable", "a");
    let base = installed(false, "io.x.Base", "1", "a");
    let kde = installed(false, "io.k.Base", "5", "a");
    let part = row("io.x.Base.GL", "2", 'i', 100);
    // a new runtime of the app brings it, not the old one it is named after
    let text = format!(
        "Required runtime for io.k.App/{ARCH}/stable (runtime/io.k.Base/{ARCH}/6) found in remote lab\n{part}{}{}",
        row("io.k.Base", "6", 'i', 30).replacen("1.", "2.", 1),
        row("io.k.App", "stable", 'u', 4).replacen("1.", "3.", 1),
    );
    let all = [app.clone(), base, kde.clone()];
    let found = assemble(Scope::System, &all, &parse_plan(&text), &[], false, &[]);
    assert_eq!((found.apps[0].size, found.addons.len()), (134_000_000, 0));
    // only the part, and nothing it could come with
    let found = assemble(
        Scope::System,
        &[app, kde],
        &parse_plan(&part),
        &[],
        false,
        &[],
    );
    assert!(found.addons.is_empty() && found.problems[0].starts_with("io.x.Base.GL is missing"));
}

#[test]
fn a_missing_part_of_a_runtime_is_an_update_of_it() {
    let old = installed(false, "io.x.Base", "1", "a");
    let base = installed(false, "io.x.Base", "2", "a");
    let mesa = installed(false, "io.x.Mesa", "1", "a");
    let all = [old, base.clone(), mesa];
    let part = row("io.x.Base.GL", "2extra", 'i', 100);
    let found = |text: &str| assemble(Scope::System, &all, &parse_plan(text), &[], false, &[]);
    let alone = found(&part).addons;
    assert_eq!((alone.len(), alone[0].size), (1, 100_000_000));
    assert_eq!(alone[0].full_ref, base.full_ref());
    // before the row of its runtime
    let second = row("io.x.Base", "2", 'u', 7).replacen("1.", "2.", 1);
    let with = found(&format!("{part}{second}")).addons;
    assert_eq!((with.len(), with[0].size), (1, 107_000_000));
}

#[test]
fn an_unmarked_architecture_is_the_consoles_own() {
    let own = installed(true, "io.x.One", "stable", "own");
    let mut other = own.clone();
    other.arch = "i386".into();
    let step = |arch: Option<&str>| Step {
        op: Op::Update,
        id: "io.x.One".into(),
        arch: arch.map(str::to_owned),
        branch: "stable".into(),
        size: 0,
    };
    let both = [other.clone(), own.clone()];
    assert_eq!(installed_for(&both, &step(None)), Some(&own));
    assert_eq!(installed_for(&both, &step(Some("i386"))), Some(&other));
    assert_eq!(
        installed_for(std::slice::from_ref(&own), &step(Some("i386"))),
        None
    );
    assert_eq!(
        installed_for(std::slice::from_ref(&other), &step(None)),
        Some(&other)
    );
}

#[test]
fn a_key_names_an_app_of_one_installation() {
    let key = app_key(Scope::User, "app/io.x.One/x86_64/stable");
    assert_eq!(
        parse_key(&key),
        Some((Scope::User, "app/io.x.One/x86_64/stable"))
    );
    for bad in [
        "app/io.x.One/x86_64/stable",
        "user:runtime/io.x/x86_64/1",
        "user:addons",
        "x:app/a/b/c",
        "user:app/--y/a/b",
    ] {
        assert_eq!(parse_key(bad), None, "{bad}");
    }
}

#[test]
fn plans_merge_without_counting_twice() {
    let base = row("io.x.Base", "1", 'u', 10);
    let second = |id| row(id, "stable", 'u', 1).replacen("1.", "2.", 1);
    let one = parse_plan(&format!("{base}{}", second("io.x.One")));
    let two = parse_plan(&format!("{base}{}", second("io.x.Two")));
    assert_eq!(merge(vec![one, two]).steps.len(), 3);
}

#[test]
fn damaged_settings_have_defaults_and_unknown_ones_stay() {
    let saved = json!({"interval": 5, "notify": "yes", "auto": true, "skipped": {"k": 1, "l": "App"}, "later": [1]});
    let settings = Settings::load(&saved);
    assert_eq!(
        (settings.interval, settings.notify, settings.auto),
        (24, true, true)
    );
    assert_eq!(settings.skipped["k"], "k");
    assert_eq!(settings.saved()["later"], json!([1]));
    assert_eq!(Settings::load(&settings.saved()), settings);
    assert_eq!(Settings::load(&json!({})), Settings::default());
    // automatic updates are the user's choice
    assert!(!Settings::default().auto);
}

#[test]
fn a_setting_takes_only_its_values() {
    let mut settings = Settings::default();
    settings.set("interval", &json!(168)).unwrap();
    settings.set("auto", &json!(true)).unwrap();
    settings.set("notify", &json!(false)).unwrap();
    assert_eq!(
        (settings.interval, settings.auto, settings.notify),
        (168, true, false)
    );
    for (name, value) in [
        ("interval", json!(1)),
        ("auto", json!(1)),
        ("notify", json!(null)),
        ("skipped", json!({})),
    ] {
        assert!(settings.set(name, &value).is_err(), "{name}");
    }
}

#[test]
fn news_names_each_build() {
    let mut checked = Checked::default();
    let app = |commit: &str| App {
        key: "system:app/a/b/c".into(),
        commit: commit.into(),
        ..App::default()
    };
    checked.system.apps = vec![app("1")];
    let first = checked.news(|_| true);
    checked.system.apps = vec![app("2")];
    assert!(!checked.news(|_| true).is_subset(&first));
    assert!(checked.news(|_| false).is_empty());
}

proptest! {
    #[test]
    fn a_key_is_read_as_it_was_written(user in any::<bool>(), app in any::<bool>(), rest in "[A-Za-z0-9_][A-Za-z0-9._+-]{0,9}(/[A-Za-z0-9_][A-Za-z0-9._+-]{0,9}){2}") {
        let scope = if user { Scope::User } else { Scope::System };
        let full_ref = format!("{}/{rest}", if app { "app" } else { "runtime" });
        let key = app_key(scope, &full_ref);
        prop_assert_eq!(parse_key(&key), app.then_some((scope, full_ref.as_str())));
    }

    /// A key that is accepted is only a scope and the whole ref of an app.
    #[test]
    fn a_key_has_nothing_else_in_it(key in "(user|system|User|)[: ]{0,2}(app|runtime|)(/?[-a-z.:é\n]{1,3}){0,4}") {
        if let Some((scope, full_ref)) = parse_key(&key) {
            prop_assert!(full_ref.starts_with("app/") && crate::parse::is_full_ref(full_ref));
            prop_assert_eq!(app_key(scope, full_ref), key);
        }
    }
}

#[test]
fn a_saved_check_without_sources_is_still_read() {
    let saved = json!({"system": {"unreachable": [{"key": "k", "id": "i", "name": "One"}]}});
    let checked: Checked = serde_json::from_value(saved).unwrap();
    let lost = &checked.system.unreachable[0];
    assert_eq!((lost.name.as_str(), lost.origin.as_str()), ("One", ""));
}
