// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! The service on a console that keeps its apps in memory.

use dk::fs::fault;

use super::*;
use crate::parse::{Listed, Offer, Step};

const ARCH: &str = std::env::consts::ARCH;

/// What a fake update of one ref does.
#[derive(Clone, Default)]
struct Ref {
    installed: Installed,
    /// The build and version offered.
    offer: Option<(String, String)>,
    permissions: Vec<String>,
    replaced: String,
    /// Why its update fails.
    fails: String,
    /// Its source is silent.
    silent: bool,
    masked: bool,
    /// Flatpak refuses to plan it.
    broken: bool,
    /// An add-on its new version needs and that does not come.
    lacks: String,
    unused: bool,
}

#[derive(Default)]
struct Fake {
    /// Sources that are gone or switched off: Flatpak says nothing about what comes from them.
    dead_sources: RefCell<BTreeSet<String>>,
    /// The sources asked for versions.
    asked: RefCell<Vec<String>>,
    /// Why the sources cannot be read.
    unreadable: Cell<bool>,
    refs: RefCell<Vec<(Scope, Ref)>>,
    now: Cell<i64>,
    /// Counts down on each look; a game runs once it is at 0.
    game_in: Cell<Option<u32>>,
    offline: Cell<bool>,
    /// No program and no installations.
    missing: Cell<bool>,
    /// The program is there, but has no installation yet.
    bare: Cell<bool>,
    running: RefCell<BTreeSet<String>>,
    /// The refs of each real update, in order.
    updated: RefCell<Vec<String>>,
    looks: Cell<u32>,
    /// What can be installed; `asks` is what the plan of any of it says about permissions.
    shop: RefCell<Vec<(Scope, Listed)>>,
    asks: RefCell<Vec<String>>,
    read: Cell<u32>,
    /// The sources that do not answer, and in which installation.
    closed: RefCell<Vec<(Scope, &'static str)>>,
    /// One more row in the plan of an installation or a removal.
    extra: RefCell<Option<Step>>,
    /// Why neither of them works.
    stuck: RefCell<String>,
    dead: RefCell<Option<Error>>,
}

impl Fake {
    fn with<T>(&self, id: &str, f: impl Fn(&mut Ref) -> T) -> T {
        let mut refs = self.refs.borrow_mut();
        f(&mut refs
            .iter_mut()
            .find(|(_, r)| r.installed.id == id)
            .unwrap()
            .1)
    }
    fn commit(&self, id: &str) -> String {
        self.with(id, |r| r.installed.commit.clone())
    }
}

impl Console for Rc<Fake> {
    fn now(&self) -> i64 {
        self.now.get()
    }
    async fn game(&self) -> bool {
        match self.game_in.get() {
            Some(0) => true,
            Some(n) => {
                self.game_in.set(Some(n - 1));
                false
            }
            None => false,
        }
    }
    fn online(&self) -> bool {
        !self.offline.get()
    }
    fn exists(&self, scope: Scope) -> bool {
        !(self.missing.get() || self.bare.get())
            && (scope == Scope::User || self.refs.borrow().iter().any(|(s, _)| *s == scope))
    }
    fn has_flatpak(&self) -> bool {
        !self.missing.get()
    }
    async fn list(&self, scope: Scope) -> Result<Vec<Installed>, Error> {
        if let Some(e) = &*self.dead.borrow() {
            return Err(e.clone());
        }
        let refs = self.refs.borrow();
        let mine = refs.iter().filter(|(s, _)| *s == scope);
        Ok(mine.map(|(_, r)| r.installed.clone()).collect())
    }
    async fn sources(&self, _scope: Scope) -> Result<BTreeSet<String>, Error> {
        if self.unreadable.get() {
            return Err(Error::other("Flatpak's list of sources is not understood"));
        }
        let refs = self.refs.borrow();
        let all = refs.iter().map(|(_, r)| r.installed.origin.clone());
        let dead = self.dead_sources.borrow();
        Ok(all.filter(|source| !dead.contains(source)).collect())
    }
    async fn offers(&self, scope: Scope, remote: &str) -> Result<Vec<Offer>, Error> {
        self.asked.borrow_mut().push(remote.into());
        let refs = self.refs.borrow();
        let mine = refs
            .iter()
            .filter(|(s, r)| *s == scope && r.installed.origin == remote);
        Ok(mine
            .filter_map(|(_, r)| {
                let (commit, version) = r.offer.clone()?;
                Some(Offer {
                    full_ref: r.installed.full_ref(),
                    version,
                    commit,
                })
            })
            .collect())
    }
    async fn catalog(&self, scope: Scope, remote: &str) -> Result<Vec<Listed>, Error> {
        self.read.set(self.read.get() + 1);
        if let Some(e) = &*self.dead.borrow() {
            return Err(e.clone());
        }
        if self.closed.borrow().contains(&(scope, remote)) {
            return Err(Error::other("error: Could not connect"));
        }
        let shop = self.shop.borrow();
        let mine = shop
            .iter()
            .filter(|(s, app)| *s == scope && app.source == remote);
        Ok(mine.map(|(_, app)| app.clone()).collect())
    }
    async fn install(
        &self,
        scope: Scope,
        source: &str,
        full_ref: &str,
        watcher: &mut dyn Watcher,
    ) -> Result<Outcome, Error> {
        assert_eq!(source, "lab");
        let id = id_of(full_ref);
        let mut outcome = Outcome {
            understood: true,
            errors: self.stuck.borrow().clone(),
            ..Outcome::default()
        };
        outcome.plan.steps.push(step(Op::Install, id));
        outcome.plan.steps.extend(self.extra.borrow().clone());
        let asks = self.asks.borrow().clone();
        if !asks.is_empty() {
            outcome.plan.permissions.insert(id.into(), asks);
        }
        tokio::task::yield_now().await;
        if watcher.agree(&outcome.plan) && outcome.errors.is_empty() {
            self.refs.borrow_mut().push((scope, a_ref(true, id, false)));
            outcome.finished = true;
        }
        Ok(outcome)
    }
    async fn uninstall(
        &self,
        scope: Scope,
        full_ref: &str,
        watcher: &mut dyn Watcher,
    ) -> Result<Outcome, Error> {
        let mut outcome = Outcome {
            understood: true,
            errors: self.stuck.borrow().clone(),
            ..Outcome::default()
        };
        outcome.plan.steps.push(step(Op::Remove, id_of(full_ref)));
        outcome.plan.steps.extend(self.extra.borrow().clone());
        if watcher.agree(&outcome.plan) && outcome.errors.is_empty() {
            let gone = |(s, r): &(Scope, Ref)| *s == scope && r.installed.full_ref() == full_ref;
            self.refs.borrow_mut().retain(|r| !gone(r));
            outcome.finished = true;
        }
        Ok(outcome)
    }
    async fn has_masks(&self, scope: Scope) -> Result<bool, Error> {
        Ok(self
            .refs
            .borrow()
            .iter()
            .any(|(s, r)| *s == scope && r.masked))
    }
    async fn running(&self) -> Result<BTreeSet<String>, Error> {
        tokio::task::yield_now().await;
        Ok(self.running.borrow().clone())
    }
    async fn update(
        &self,
        scope: Scope,
        refs: &[String],
        watcher: &mut dyn Watcher,
    ) -> Result<Outcome, Error> {
        self.looks.set(self.looks.get() + 1);
        let mut outcome = Outcome::default();
        let mut mine = vec![];
        for (at, (s, r)) in self.refs.borrow().iter().enumerate() {
            let full_ref = r.installed.full_ref();
            if *s != scope || !(refs.is_empty() || refs.contains(&full_ref)) {
                continue;
            }
            if self.dead_sources.borrow().contains(&r.installed.origin) {
                continue;
            }
            if r.broken {
                outcome.errors = format!(
                    "error: The application {full_ref} requires a runtime which was not found"
                );
                return Ok(outcome);
            }
            if r.silent {
                outcome.errors += &format!(
                    "Warning: Treating remote fetch error as non-fatal since {full_ref} is already installed: x\n"
                );
                continue;
            }
            if r.masked {
                continue;
            }
            if !r.lacks.is_empty() {
                outcome.plan.steps.push(Step {
                    op: Op::Install,
                    id: r.lacks.clone(),
                    arch: None,
                    branch: "stable".into(),
                    size: 1_000_000,
                });
            }
            if r.offer.is_none() {
                continue;
            }
            mine.push(at);
            let id = r.installed.id.clone();
            outcome.plan.steps.push(Step {
                op: Op::Update,
                id: id.clone(),
                arch: None,
                branch: r.installed.branch.clone(),
                size: 1_000_000,
            });
            if !r.permissions.is_empty() {
                outcome
                    .plan
                    .permissions
                    .insert(id.clone(), r.permissions.clone());
            }
            if !r.replaced.is_empty() {
                outcome.plan.replaced.insert(id, r.replaced.clone());
            }
        }
        outcome.understood = true;
        if outcome.plan.steps.is_empty() || !watcher.agree(&outcome.plan) {
            return Ok(outcome);
        }
        outcome.finished = true;
        for (step, at) in mine.iter().enumerate() {
            watcher.progress(Progress {
                step: step + 1,
                of: mine.len(),
                percent: 50,
            });
            tokio::task::yield_now().await;
            let r = &mut self.refs.borrow_mut()[*at].1;
            self.updated.borrow_mut().push(r.installed.id.clone());
            if r.fails.is_empty() {
                (r.installed.commit, r.installed.version) = r.offer.take().unwrap();
            } else {
                outcome.finished = false;
                outcome.errors += &format!("Error: {}\n", r.fails);
            }
        }
        Ok(outcome)
    }
    async fn remove_unused(
        &self,
        scope: Scope,
        watcher: &mut dyn Watcher,
    ) -> Result<Outcome, Error> {
        let mut outcome = Outcome {
            understood: true,
            ..Outcome::default()
        };
        let is_unused = |(s, r): &(Scope, Ref)| *s == scope && r.unused;
        for (_, r) in self.refs.borrow().iter().filter(|r| is_unused(r)) {
            outcome.plan.steps.push(Step {
                op: Op::Remove,
                id: r.installed.id.clone(),
                arch: None,
                branch: r.installed.branch.clone(),
                size: 0,
            });
        }
        if !outcome.plan.steps.is_empty() && watcher.agree(&outcome.plan) {
            self.refs.borrow_mut().retain(|r| !is_unused(r));
            outcome.finished = true;
        }
        Ok(outcome)
    }
}

fn step(op: Op, id: &str) -> Step {
    Step {
        op,
        id: id.into(),
        arch: None,
        branch: "stable".into(),
        size: 1_000_000,
    }
}

fn a_ref(app: bool, id: &str, offered: bool) -> Ref {
    Ref {
        installed: Installed {
            app,
            id: id.into(),
            arch: ARCH.into(),
            branch: "stable".into(),
            name: id.rsplit('.').next().unwrap().into(),
            version: "1".into(),
            commit: "old".into(),
            origin: "lab".into(),
            size: 7,
        },
        offer: offered.then(|| ("new".into(), "2".into())),
        ..Ref::default()
    }
}

struct Test {
    fake: Rc<Fake>,
    service: Rc<Service<Rc<Fake>>>,
    folder: PathBuf,
}

impl Test {
    /// The system has One, Two and the add-on Mesa, all with an update; the user has Mine without one.
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("flatpaks-service-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let fake = Rc::new(Fake::default());
        fake.now.set(1_800_000_000);
        *fake.refs.borrow_mut() = vec![
            (Scope::System, a_ref(true, "io.x.One", true)),
            (Scope::System, a_ref(true, "io.x.Two", true)),
            (Scope::System, a_ref(false, "io.x.Mesa", true)),
            (Scope::User, a_ref(true, "io.x.Mine", false)),
        ];
        let service = Self::service(&fake, &folder);
        Self {
            fake,
            service,
            folder,
        }
    }
    fn service(fake: &Rc<Fake>, folder: &Path) -> Rc<Service<Rc<Fake>>> {
        let service = Service::new(fake.clone(), folder, folder, "1.0.0".into(), folder);
        service.start();
        Rc::new(service)
    }
    fn restart(&mut self) {
        self.service = Self::service(&self.fake, &self.folder);
    }
    fn run<F: Future>(&self, f: F) -> F::Output {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tokio::task::LocalSet::new().block_on(&runtime, f)
    }
    /// Until the operation the call started is over.
    async fn idle(&self) {
        while self.service.job.borrow().is_some() {
            tokio::task::yield_now().await;
        }
    }
    /// The button, with the panel open until the end: it takes the notice and shows nothing.
    fn check(&self) {
        self.check_and_close();
        self.notices();
    }
    /// The button, with the panel closed meanwhile.
    fn check_and_close(&self) {
        self.run(async {
            self.service.clone().check((false,)).await.unwrap();
            self.idle().await;
        });
    }
    /// What opening the panel does.
    fn open(&self) {
        self.run(async {
            self.service.clone().check((true,)).await.unwrap();
            self.idle().await;
        });
    }
    fn update(&self, keys: &[&str]) -> Result<Value, Error> {
        self.accept(keys, None)
    }
    /// With what the window showed for each entry.
    fn accept(&self, keys: &[&str], accepted: Option<Value>) -> Result<Value, Error> {
        let keys = keys.iter().map(|key| (*key).to_owned()).collect();
        let accepted = accepted.map(|shown| serde_json::from_value(shown).unwrap());
        self.run(async {
            let answer = self.service.clone().update((keys, accepted)).await;
            self.idle().await;
            answer
        })
    }
    fn search(&self, text: &str) -> Result<Value, Error> {
        let answer = self.run(self.service.clone().search((text.into(),)))?;
        Ok(answer["found"].clone())
    }
    fn found(&self, text: &str) -> Vec<String> {
        let found = self.search(text).unwrap();
        let items = found["items"].as_array().unwrap().iter();
        items
            .map(|i| i["name"].as_str().unwrap().to_owned())
            .collect()
    }
    fn look_at(&self, key: &str) -> Result<Value, Error> {
        let service = self.service.clone();
        let answer = self.run(service.look_at((key.into(), "lab".into())))?;
        Ok(answer["offer"].clone())
    }
    /// Installs with what was shown and gives how it ended.
    fn install(&self, key: &str, accepted: &[&str]) -> Value {
        let accepted = accepted.iter().map(|a| (*a).to_owned()).collect();
        self.run(async {
            let service = self.service.clone();
            let call = service.install((key.into(), "lab".into(), accepted));
            call.await.unwrap();
            self.idle().await;
        });
        self.state()["results"][0].clone()
    }
    fn uninstall(&self, key: &str) -> Value {
        self.run(async {
            let service = self.service.clone();
            service.uninstall((key.into(),)).await.unwrap();
            self.idle().await;
        });
        self.state()["results"][0].clone()
    }
    fn tick(&self) {
        self.run(self.service.tick()).unwrap();
    }
    fn notices(&self) -> Vec<Value> {
        let answer = self.run(self.service.clone().take_notices(())).unwrap();
        answer["state"].as_array().unwrap().clone()
    }
    fn state(&self) -> Value {
        self.service.public()
    }
    fn names(&self, list: &str) -> Vec<String> {
        let state = self.state();
        let list = state[list].as_array().unwrap().iter();
        list.map(|a| a["name"].as_str().unwrap().to_owned())
            .collect()
    }
    fn option(&self, name: &str, value: Value) {
        self.run(self.service.clone().set_option((name.into(), value)))
            .unwrap();
    }
    fn later(&self, hours: i64) {
        self.fake.now.set(self.fake.now.get() + hours * HOUR);
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn key(id: &str) -> String {
    format!("system:app/{id}/{ARCH}/stable")
}

const ADDONS: &str = "system:addons";

#[test]
fn a_check_lists_apps_before_addons_and_survives_a_restart() {
    let mut t = Test::new("check");
    t.check();
    assert_eq!(t.names("apps"), ["One", "Two"]);
    assert_eq!(t.state()["addons"][0]["items"][0]["name"], "Mesa");
    assert_eq!(t.state()["checked_at"], 1_800_000_000);
    assert_eq!(t.state()["error"], "");
    let answer = t.run(t.service.clone().get_state(())).unwrap();
    assert_eq!(answer["state"], t.state());
    t.restart();
    assert_eq!(t.names("apps"), ["One", "Two"]);
}

#[test]
fn damaged_settings_come_back_from_their_copy() {
    let mut t = Test::new("damaged-settings");
    t.option("interval", json!(6));
    for text in ["{", "[]"] {
        std::fs::write(t.folder.join("settings.json"), text).unwrap();
        t.restart();
        assert_eq!(t.state()["settings"]["interval"], 6, "{text}");
    }
}

#[test]
fn the_updater_ends_with_the_plugin_and_needs_a_home_folder() {
    let t = Test::new("updater");
    t.service.stop();
    let check = t.service.clone().updates_check((Channel::Stable,));
    let download = t.service.clone();
    let download = download.updates_download(("1.0.1".into(), Channel::Stable));
    for answer in [t.run(check), t.run(download)] {
        let answer = answer.unwrap();
        assert_eq!(answer["ok"], false);
        assert!(answer["error"].as_str().unwrap().contains("cancelled"));
    }
    assert!(updater(Path::new("home"), "1.0.0").is_none());
}

#[test]
fn a_damaged_last_check_is_an_empty_list() {
    let mut t = Test::new("damaged");
    t.check();
    for text in ["{", "{\"system\": 3}"] {
        let _ = std::fs::remove_file(t.folder.join("last-check.json.last-good"));
        std::fs::write(t.folder.join("last-check.json"), text).unwrap();
        t.restart();
        assert!(t.names("apps").is_empty());
    }
}

#[test]
fn no_answer_is_never_up_to_date() {
    let t = Test::new("silent");
    t.check();
    t.later(1);
    for id in ["io.x.One", "io.x.Two", "io.x.Mesa", "io.x.Mine"] {
        t.fake.with(id, |r| r.silent = true);
    }
    t.check();
    let state = t.state();
    assert!(
        state["error"]
            .as_str()
            .unwrap()
            .contains("No answer from lab")
    );
    assert_eq!(state["checked_at"], 1_800_000_000);
    assert_eq!(t.names("apps"), ["One", "Two"]);
}

#[test]
fn one_silent_source_does_not_hide_the_others() {
    let t = Test::new("partly");
    t.check();
    t.later(1);
    t.fake.with("io.x.One", |r| {
        r.silent = true;
        r.installed.origin = "bad".into();
    });
    t.check();
    let state = t.state();
    assert_eq!(
        state["problems"],
        json!(["No answer from bad, so 1 item was not checked."])
    );
    assert_eq!(
        (state["error"].as_str(), state["checked_at"].as_i64()),
        (Some(""), Some(1_800_000_000))
    );
    let mut names = t.names("apps");
    names.sort();
    assert_eq!(names, ["One", "Two"]);
}

#[test]
fn one_silent_installation_is_a_problem_and_no_failure() {
    let t = Test::new("one-silent");
    for id in ["io.x.One", "io.x.Two", "io.x.Mesa"] {
        t.fake.with(id, |r| r.silent = true);
    }
    t.check();
    assert_eq!(t.state()["error"], "");
    assert_eq!(
        t.state()["problems"],
        json!([
            "The system's apps were not checked. No answer from lab. Check the internet connection."
        ])
    );
}

#[test]
fn a_silent_source_keeps_only_updates_that_still_wait() {
    let t = Test::new("still");
    let other = a_ref(false, "io.x.Other", true);
    t.fake.refs.borrow_mut().push((Scope::System, other));
    t.check();
    for id in ["io.x.One", "io.x.Other"] {
        t.fake.with(id, |r| r.silent = true);
    }
    t.check();
    assert_eq!(t.names("apps").len(), 2);
    let addons = t.state()["addons"][0]["items"].clone();
    assert_eq!(addons.as_array().unwrap().len(), 2);
    // something else has updated it
    t.fake
        .with("io.x.One", |r| r.installed.version = "2".into());
    t.check();
    assert_eq!(t.names("apps"), ["Two"]);
}

#[test]
fn an_app_flatpak_cannot_plan_does_not_hide_the_others() {
    let t = Test::new("broken");
    t.fake.with("io.x.One", |r| r.broken = true);
    let locale = a_ref(false, "io.x.One.Locale", true);
    t.fake.refs.borrow_mut().push((Scope::System, locale));
    t.check();
    assert_eq!(t.names("apps"), ["Two"]);
    let problem = t.state()["problems"][0].as_str().unwrap().to_owned();
    assert!(
        problem.starts_with("One could not be checked.") && problem.contains("requires a runtime")
    );
    assert_eq!(t.state()["addons"][0]["items"].as_array().unwrap().len(), 1);
}

#[test]
fn without_flatpak_the_panel_says_so() {
    let t = Test::new("none");
    *t.fake.dead.borrow_mut() = Some(Error::new(NO_FLATPAK, "x"));
    t.check();
    assert_eq!(t.state()["error"], MISSING);
    // nor any installation
    *t.fake.dead.borrow_mut() = None;
    t.fake.missing.set(true);
    t.later(1);
    t.check();
    assert_eq!(
        (&t.state()["error"], &t.state()["checked_at"]),
        (&json!(MISSING), &json!(0))
    );
    let e = t.run(t.service.clone().find_unused(())).unwrap_err();
    assert_eq!(e.message(), MISSING);
    // the program alone, before its first app
    t.fake.missing.set(false);
    t.fake.bare.set(true);
    t.check();
    assert_eq!(t.state()["error"], "");
}

#[test]
fn an_empty_installation_is_no_answer() {
    let t = Test::new("empty");
    t.option("auto", json!(true));
    t.fake.refs.borrow_mut().pop(); // the user's only app
    t.check();
    t.later(24);
    for id in ["io.x.One", "io.x.Two", "io.x.Mesa"] {
        t.fake.with(id, |r| r.silent = true);
    }
    t.tick();
    assert!(t.state()["error"].as_str().unwrap().contains("No answer"));
    assert!(t.notices().is_empty());
    for id in ["io.x.One", "io.x.Two", "io.x.Mesa"] {
        t.fake.with(id, |r| r.silent = false);
    }
    t.later(1);
    t.tick();
    assert_eq!(t.fake.updated.borrow().len(), 3);
}

#[test]
fn what_had_no_answer_is_not_updated() {
    let t = Test::new("half");
    let other = a_ref(false, "io.x.Other", true);
    t.fake.refs.borrow_mut().push((Scope::System, other));
    t.check();
    t.fake.with("io.x.Other", |r| r.silent = true);
    t.update(&[ADDONS]).unwrap();
    let state = t.state();
    let result = &state["results"][0];
    assert_eq!(result["ok"], false);
    assert!(
        result["error"]
            .as_str()
            .unwrap()
            .starts_with("Not in place: Other.")
    );
    let items = state["addons"][0]["items"].as_array().unwrap();
    assert_eq!((items.len(), &items[0]["name"]), (1, &json!("Other")));
}

#[test]
fn a_stopped_queue_stays_stopped_until_the_next_check() {
    let t = Test::new("stopped");
    t.check();
    t.option("auto", json!(true));
    t.run(async {
        let me = &t.service;
        let keys = vec![key("io.x.One"), key("io.x.Two"), ADDONS.into()];
        me.clone().update((keys, None)).await.unwrap();
        while me.job.borrow().as_ref().is_none_or(|j| j.percent.is_none()) {
            tokio::task::yield_now().await;
        }
        me.clone().stop_queue(()).await.unwrap();
        t.idle().await;
    });
    t.tick();
    // opening the panel later does not start it either
    t.later(1);
    t.run(async {
        t.service.clone().check((true,)).await.unwrap();
        t.idle().await;
    });
    t.tick();
    assert_eq!(*t.fake.updated.borrow(), ["io.x.One"]);
    t.later(24);
    t.tick();
    assert_eq!(t.fake.updated.borrow().len(), 3);
}

#[test]
fn a_running_automatic_update_follows_the_settings() {
    for (name, option) in [
        ("skip-now", None),
        ("off-now", Some(("auto", json!(false)))),
        ("by-hand-now", Some(("interval", json!(0)))),
    ] {
        let off = option.is_some();
        let t = Test::new(name);
        t.option("auto", json!(true));
        t.run(async {
            let me = &t.service;
            let change = async {
                while me.job.borrow().as_ref().is_none_or(|j| j.percent.is_none()) {
                    tokio::task::yield_now().await;
                }
                if let Some((option, value)) = option {
                    me.clone().set_option((option.into(), value)).await.unwrap();
                } else {
                    me.clone()
                        .set_skipped((key("io.x.Two"), true))
                        .await
                        .unwrap();
                }
            };
            let (tick, ()) = tokio::join!(me.tick(), change);
            tick.unwrap();
        });
        let expected: &[&str] = if off {
            &["io.x.One"]
        } else {
            &["io.x.One", "io.x.Mesa"]
        };
        assert_eq!(*t.fake.updated.borrow(), expected, "{name}");
    }
}

#[test]
fn waiting_for_a_running_app_leaves_the_last_results() {
    let t = Test::new("waits");
    t.option("auto", json!(true));
    t.fake.with("io.x.One", |r| r.fails = "odd".into());
    t.fake.running.borrow_mut().insert("io.x.Two".into());
    t.tick();
    let results = t.state()["results"].clone();
    assert_eq!(results.as_array().unwrap().len(), 2);
    let saved = t.folder.join("last-check.json");
    std::fs::remove_file(&saved).unwrap();
    t.notices();
    t.run(async {
        // nothing is shown as running meanwhile
        let look = async {
            for _ in 0..5 {
                assert!(t.service.job.borrow().is_none());
                tokio::task::yield_now().await;
            }
        };
        tokio::join!(t.service.tick(), look).0.unwrap();
    });
    assert_eq!(t.state()["results"], results);
    assert!(!saved.exists() && t.notices().is_empty());
    // it is closed, but the network is gone
    t.fake.running.borrow_mut().clear();
    t.fake.offline.set(true);
    t.tick();
    assert_eq!(t.state()["results"], results);
}

#[test]
fn the_first_look_after_a_start_checks_again() {
    let mut t = Test::new("cut");
    t.check();
    t.restart();
    let looks = t.fake.looks.get();
    let open = |t: &Test| {
        t.run(async {
            t.service.clone().check((true,)).await.unwrap();
            t.idle().await;
        });
        t.fake.looks.get()
    };
    let first = open(&t);
    assert!(first > looks);
    assert_eq!(open(&t), first);
}

#[test]
fn addons_of_both_installations_have_their_own_names() {
    let t = Test::new("both");
    let mine = a_ref(false, "io.x.Codecs", true);
    t.fake.refs.borrow_mut().push((Scope::User, mine));
    t.check();
    t.update(&[ADDONS, "user:addons"]).unwrap();
    assert_eq!(t.names("results"), ["Add-ons (system)", "Add-ons (user)"]);
}

#[test]
fn updates_go_one_by_one_and_a_failure_stops_nothing() {
    let t = Test::new("update");
    t.check();
    t.fake.with("io.x.One", |r| {
        r.fails = "Not enough disk space to complete this operation".into()
    });
    t.fake.running.borrow_mut().insert("io.x.Two".into());
    t.update(&[&key("io.x.One"), &key("io.x.Two"), ADDONS])
        .unwrap();
    assert_eq!(
        *t.fake.updated.borrow(),
        ["io.x.One", "io.x.Two", "io.x.Mesa"]
    );
    let state = t.state();
    let results = state["results"].as_array().unwrap();
    let ok: Vec<_> = results.iter().map(|r| r["ok"].as_bool().unwrap()).collect();
    assert_eq!(ok, [false, true, true]);
    assert!(results[0]["error"].as_str().unwrap().contains("free space"));
    assert_eq!(
        (&results[0]["restart"], &results[1]["restart"]),
        (&json!(false), &json!(true))
    );
    // the truth is read again
    assert_eq!(t.names("apps"), ["One"]);
    assert_eq!(state["job"], Value::Null);
    assert_eq!(
        t.notices(),
        [
            json!({"kind": "finished", "what": "update", "auto": false, "keys": [key("io.x.Two"), ADDONS], "done": ["Two", "Add-ons"], "partial": [], "failed": ["One"], "restart": ["Two"]})
        ]
    );
    assert!(t.notices().is_empty());
}

#[test]
fn an_app_without_a_new_addon_is_updated_in_part() {
    let t = Test::new("partial");
    t.fake
        .with("io.x.One", |r| r.lacks = "io.x.One.Locale".into());
    t.fake.with("io.x.Two", |r| r.fails = "odd".into());
    // both are open
    let open = ["io.x.One", "io.x.Two"].map(str::to_owned);
    t.fake.running.borrow_mut().extend(open);
    t.check();
    t.update(&[&key("io.x.One"), &key("io.x.Two")]).unwrap();
    let state = t.state();
    let results = state["results"].as_array().unwrap();
    assert_eq!(
        (&results[0]["ok"], &results[0]["partial"]),
        (&json!(false), &json!(true))
    );
    let error = results[0]["error"].as_str().unwrap();
    assert!(error.starts_with("It is updated, but not all of its add-ons are."));
    assert_eq!(
        (&results[1]["ok"], &results[1]["partial"]),
        (&json!(false), &json!(false))
    );
    let notice = &t.notices()[0];
    assert_eq!(
        (&notice["done"], &notice["partial"], &notice["failed"]),
        (&json!([]), &json!(["One"]), &json!(["Two"]))
    );
    assert_eq!(results[0]["restart"], true);
    assert_eq!(notice["restart"], json!(["One"]));
    // now only the add-on is left to come: nothing new to start the app for
    t.service.checked.borrow_mut().system.apps = vec![crate::state::App {
        key: key("io.x.One"),
        id: "io.x.One".into(),
        ..Default::default()
    }];
    t.update(&[&key("io.x.One")]).unwrap();
    let state = t.state();
    let result = &state["results"][0];
    assert_eq!(
        (&result["partial"], &result["restart"]),
        (&json!(true), &json!(false))
    );
}

#[test]
fn an_update_flatpak_only_claims_is_a_failure() {
    let step = |op, id: &str| Step {
        op,
        id: id.into(),
        arch: None,
        branch: "stable".into(),
        size: 0,
    };
    let plan = Plan {
        steps: vec![
            step(Op::Update, "io.x.One"),
            step(Op::Update, "io.x.One.Locale"),
            step(Op::Install, "io.x.New"),
            step(Op::Remove, "io.x.Old"),
        ],
        ..Plan::default()
    };
    let list = |one: &str| {
        let mut one_app = a_ref(true, "io.x.One", false).installed;
        one_app.commit = one.into();
        vec![one_app, a_ref(false, "io.x.One.Locale", false).installed]
    };
    let mut after = list("old");
    assert_eq!(
        unfinished(&plan, &list("old"), &after, true),
        ["io.x.One", "io.x.New"]
    );
    after = list("new");
    after.push(a_ref(false, "io.x.New", false).installed);
    assert!(unfinished(&plan, &list("old"), &after, true).is_empty());
    // another language of the same build counts only when Flatpak ended well
    assert_eq!(
        unfinished(&plan, &list("old"), &after, false),
        ["io.x.One.Locale"]
    );
}

#[test]
fn new_permissions_need_the_users_yes_and_no_more_than_they_saw() {
    let t = Test::new("permissions");
    let (one, two) = (key("io.x.One"), key("io.x.Two"));
    let error = |at: usize| {
        t.state()["results"][at]["error"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    t.fake
        .with("io.x.One", |r| r.permissions = vec!["network".into()]);
    t.check();
    assert_eq!(t.state()["apps"][0]["permissions"], json!(["network"]));
    t.update(&[&one]).unwrap();
    assert_eq!(t.fake.commit("io.x.One"), "old");
    assert!(error(0).contains("on its own page"));
    // the window stays open while a check finds that both want more
    t.fake
        .with("io.x.One", |r| r.permissions.push("home".into()));
    t.fake
        .with("io.x.Two", |r| r.permissions = vec!["devices".into()]);
    t.check();
    t.accept(&[&one, &two], Some(json!({one.clone(): ["network"]})))
        .unwrap();
    assert_eq!(t.fake.commit("io.x.One"), "old");
    assert!(error(0).contains("more permissions"));
    assert_eq!(t.fake.commit("io.x.Two"), "old");
    assert!(error(1).contains("on its own page"));
    // what was shown for one app counts for no other
    let shown = json!({one.clone(): ["network", "home", "devices"], two.clone(): []});
    t.accept(&[&one, &two], Some(shown)).unwrap();
    assert_eq!(t.fake.commit("io.x.One"), "new");
    assert_eq!(t.fake.commit("io.x.Two"), "old");
    // nor for an entry that is not updated
    let other = t.accept(&[&two], Some(json!({one: ["network"]})));
    assert_eq!(other.unwrap_err().message(), GONE);
}

#[test]
fn a_replaced_or_held_app_is_left_alone() {
    let t = Test::new("replaced");
    t.fake.with("io.x.One", |r| r.replaced = "io.x.Next".into());
    t.fake.with("io.x.Two", |r| r.masked = true);
    t.check();
    let state = t.state();
    assert_eq!(
        (
            state["apps"][0]["replaced"].as_str(),
            state["apps"][1]["held"].as_bool()
        ),
        (Some("io.x.Next"), Some(true))
    );
    assert_eq!(t.names("apps"), ["One", "Two"]);
    assert_eq!(t.service.queue(|_| true), [ADDONS]);
    t.update(&[&key("io.x.One")]).unwrap();
    assert_eq!(t.fake.commit("io.x.One"), "old");
}

#[test]
fn only_entries_of_the_list_are_updated() {
    let t = Test::new("unknown");
    t.check();
    for bad in [
        "system:app/io.x.Mine/a/stable",
        "user:addons",
        "--force",
        "",
    ] {
        assert_eq!(t.update(&[bad]).unwrap_err().message(), GONE);
    }
    assert!(t.update(&[]).is_err());
    assert!(t.fake.updated.borrow().is_empty());
    // gone since the check
    t.fake.refs.borrow_mut().remove(0);
    t.update(&[&key("io.x.One")]).unwrap();
    assert!(
        t.state()["results"][0]["error"]
            .as_str()
            .unwrap()
            .contains("not installed any more")
    );
}

#[test]
fn one_operation_at_a_time_and_a_queue_stops_after_its_item() {
    let t = Test::new("busy");
    t.check();
    t.run(async {
        let me = &t.service;
        me.clone()
            .update((vec![key("io.x.One"), key("io.x.Two")], None))
            .await
            .unwrap();
        // One has started
        while me
            .job
            .borrow()
            .as_ref()
            .is_none_or(|job| job.percent.is_none())
        {
            tokio::task::yield_now().await;
        }
        let job = t.state()["job"].clone();
        assert_eq!(
            (&job["index"], &job["total"], &job["percent"]),
            (&json!(1), &json!(2), &json!(50))
        );
        assert_eq!(
            me.clone().check((false,)).await.unwrap_err().message(),
            BUSY
        );
        assert!(me.clone().check((true,)).await.is_ok());
        assert!(me.clone().find_unused(()).await.is_err());
        assert_eq!(
            me.clone().stop_queue(()).await.unwrap()["state"]["job"]["stopping"],
            true
        );
        t.idle().await;
    });
    assert_eq!(*t.fake.updated.borrow(), ["io.x.One"]);
    assert_eq!(t.names("apps"), ["Two"]);
    // it was closed, so there is nothing to start again
    assert_eq!(t.state()["results"][0]["restart"], false);
}

#[test]
fn what_is_updated_leaves_the_list_also_without_a_new_answer() {
    let t = Test::new("forget");
    t.check();
    t.run(async {
        let me = &t.service;
        let keys = vec![key("io.x.One")];
        me.clone().update((keys, None)).await.unwrap();
        while me.job.borrow().as_ref().is_none_or(|j| j.percent.is_none()) {
            tokio::task::yield_now().await;
        }
        for id in ["io.x.One", "io.x.Two", "io.x.Mesa"] {
            t.fake.with(id, |r| r.silent = true);
        }
        t.idle().await;
    });
    assert_eq!(t.state()["results"][0]["ok"], true);
    assert_eq!(t.names("apps"), ["Two"]);
}

#[test]
fn an_update_flatpak_does_not_plan_is_a_failure() {
    let t = Test::new("unplanned");
    t.check();
    t.fake.with("io.x.One", |r| r.broken = true);
    t.fake.with("io.x.Two", |r| r.silent = true);
    t.update(&[&key("io.x.One"), &key("io.x.Two")]).unwrap();
    let results = t.state()["results"].clone();
    for (at, why) in ["requires a runtime", "internet connection"]
        .iter()
        .enumerate()
    {
        assert_eq!(results[at]["ok"], false);
        assert!(results[at]["error"].as_str().unwrap().contains(why));
    }
}

#[test]
fn the_last_results_stay_until_the_user_checks() {
    let t = Test::new("results");
    t.check();
    t.update(&[&key("io.x.One")]).unwrap();
    t.later(1);
    t.open();
    assert_eq!(t.names("results"), ["One"]);
    t.check();
    assert!(t.names("results").is_empty());
}

#[test]
fn a_panic_gives_the_place_back() {
    let t = Test::new("panic");
    t.run(async {
        let me = t.service.clone();
        me.spawn(Kind::Check, |_| async { panic!("a bug") })
            .unwrap();
        t.idle().await;
    });
    t.check();
}

#[test]
fn the_background_check_tells_each_update_once() {
    let mut t = Test::new("once");
    t.tick();
    let notices = t.notices();
    assert_eq!(
        (
            &notices[0]["kind"],
            &notices[0]["apps"],
            &notices[0]["addons"]
        ),
        (&json!("available"), &json!(["One", "Two"]), &json!(1))
    );
    assert!(t.fake.updated.borrow().is_empty());
    // not due yet, then due with nothing new, also after a restart
    let looks = t.fake.looks.get();
    t.later(23);
    t.tick();
    assert_eq!(t.fake.looks.get(), looks);
    t.later(1);
    t.tick();
    assert!(t.fake.looks.get() > looks && t.notices().is_empty());
    t.restart();
    t.later(24);
    t.tick();
    assert!(t.notices().is_empty());
    t.fake
        .with("io.x.One", |r| r.offer = Some(("newer".into(), "3".into())));
    t.later(24);
    t.tick();
    // only what is new, not everything that waits
    let notices = t.notices();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        (&notices[0]["apps"], &notices[0]["addons"]),
        (&json!(["One"]), &json!(0))
    );
    t.later(24);
    t.tick();
    assert!(t.notices().is_empty());
}

#[test]
fn a_notice_nobody_took_is_told_again() {
    let mut t = Test::new("untaken");
    t.tick();
    t.restart();
    t.later(24);
    t.tick();
    assert_eq!(t.notices().len(), 1);
}

#[test]
fn what_the_user_saw_in_the_panel_is_not_announced() {
    let t = Test::new("seen");
    t.check();
    t.later(24);
    t.tick();
    assert!(t.notices().is_empty());
}

#[test]
fn a_check_that_outlives_the_panel_is_announced_once() {
    let t = Test::new("outlives");
    t.open();
    let notices = t.notices();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0]["apps"], json!(["One", "Two"]));
    t.later(24);
    t.tick();
    t.later(1);
    t.open();
    assert!(t.notices().is_empty());
    // only about what waits for the user, as in the background
    let t = Test::new("outlives-auto");
    t.option("auto", json!(true));
    t.open();
    assert!(t.notices().is_empty());
    // notifications come with background checks only
    let t = Test::new("outlives-never");
    t.option("interval", json!(0));
    t.open();
    assert!(t.notices().is_empty());
}

#[test]
fn a_check_by_hand_that_outlives_the_panel_is_announced_too() {
    let t = Test::new("by-hand");
    t.check_and_close();
    assert_eq!(t.notices()[0]["apps"], json!(["One", "Two"]));
    t.later(24);
    t.tick();
    t.check_and_close();
    assert!(t.notices().is_empty());
    for (name, value) in [("notify", json!(false)), ("interval", json!(0))] {
        let t = Test::new(name);
        t.option(name, value);
        t.check_and_close();
        assert!(t.notices().is_empty(), "{name}");
    }
}

#[test]
fn skipped_apps_and_switched_off_notifications_stay_quiet() {
    let t = Test::new("quiet");
    t.check();
    t.run(t.service.clone().set_skipped((key("io.x.One"), true)))
        .unwrap();
    assert_eq!(
        t.service.queue(|_| true),
        [key("io.x.Two").as_str(), ADDONS]
    );
    for id in ["io.x.One", "io.x.Mesa"] {
        t.fake
            .with(id, |r| r.offer = Some(("newer".into(), "3".into())));
    }
    t.option("notify", json!(false));
    t.later(24);
    t.tick();
    assert!(t.notices().is_empty());
    t.option("notify", json!(true));
    t.later(24);
    t.tick();
    // the add-on is new; Two was on the screen already
    let notice = &t.notices()[0];
    assert_eq!(
        (&notice["apps"], &notice["addons"]),
        (&json!([]), &json!(1))
    );
    assert!(
        t.run(t.service.clone().set_skipped(("nothing".into(), true)))
            .is_err()
    );
    t.run(t.service.clone().set_skipped((key("io.x.One"), false)))
        .unwrap();
    assert_eq!(t.service.queue(|_| true).len(), 3);
}

#[test]
fn only_an_automatic_update_is_quiet_without_notifications() {
    let t = Test::new("quiet-end");
    t.option("notify", json!(false));
    t.option("auto", json!(true));
    t.fake.running.borrow_mut().insert("io.x.One".into());
    t.tick();
    assert_eq!(t.fake.updated.borrow().len(), 2);
    assert!(t.notices().is_empty());
    t.update(&[&key("io.x.One")]).unwrap();
    assert_eq!(t.notices()[0]["kind"], "finished");
}

#[test]
fn with_nothing_to_do_the_background_leaves_the_console_alone() {
    // updates wait, but only for the user; or there are none
    for (name, option, offered) in [
        ("not-auto", ("auto", json!(false)), true),
        ("by-hand-only", ("interval", json!(0)), true),
        ("up-to-date", ("auto", json!(true)), false),
    ] {
        let t = Test::new(name);
        t.option("auto", json!(true));
        t.option(option.0, option.1);
        if !offered {
            for id in ["io.x.One", "io.x.Two", "io.x.Mesa"] {
                t.fake.with(id, |r| r.offer = None);
            }
        }
        t.check();
        t.fake.game_in.set(Some(9));
        t.tick();
        assert_eq!(t.fake.game_in.get(), Some(9), "{name}");
    }
}

#[test]
fn the_background_goes_on_and_looks_at_nothing_right_after_the_start() {
    let t = Test::new("start");
    let ended = t.run(async {
        let moment = Duration::from_millis(1);
        tokio::time::timeout(moment, t.service.background()).await
    });
    assert!(ended.is_err());
    assert_eq!(t.fake.looks.get(), 0);
}

#[test]
fn nothing_starts_in_the_background_when_it_should_not() {
    let t = Test::new("wait");
    t.fake.game_in.set(Some(0));
    t.tick();
    t.fake.game_in.set(None);
    t.fake.offline.set(true);
    t.tick();
    t.fake.offline.set(false);
    t.option("interval", json!(0));
    t.tick();
    assert_eq!(t.fake.looks.get(), 0);
    // back online after days asleep: once
    t.option("interval", json!(24));
    t.later(80);
    t.tick();
    let looks = t.fake.looks.get();
    t.tick();
    assert!(looks > 0 && t.fake.looks.get() == looks);
}

#[test]
fn a_failed_check_is_repeated_after_an_hour() {
    let t = Test::new("retry");
    *t.fake.dead.borrow_mut() = Some(Error::other("error: odd"));
    t.tick();
    assert_eq!(t.state()["error"], "Flatpak says: odd");
    *t.fake.dead.borrow_mut() = None;
    t.tick();
    assert!(t.names("apps").is_empty());
    t.later(1);
    t.tick();
    assert_eq!(t.names("apps").len(), 2);
}

#[test]
fn every_failure_tells_its_reason() {
    let t = shop("reasons");
    t.check();
    let (one, paint) = (key("io.x.One"), key("io.x.Paint"));
    for (message, why) in [
        (
            "Flatpak printed too much",
            "Flatpak says: Flatpak printed too much",
        ),
        ("error: odd", "Flatpak says: odd"),
        ("\nNote that x\nerror: odd", "Flatpak says: odd"),
        ("\nNote that x\n", "Flatpak says: Note that x"),
        (
            "Warning: Treating remote fetch error as non-fatal since x",
            "There was no answer from its source. Try again later.",
        ),
        (
            "flatpak list took too long",
            "The download failed. Check the internet connection and try again.",
        ),
        (
            "garbled plan\nodd",
            "Its list of changes does not look right, so it was left alone.",
        ),
        (" \n", "Flatpak gave no reason."),
        ("", "Flatpak gave no reason."),
    ] {
        *t.fake.dead.borrow_mut() = Some(Error::other(message));
        t.update(&[&one]).unwrap();
        assert_eq!(t.state()["results"][0]["error"], why, "update: {message}");
        assert_eq!(t.uninstall(&one)["error"], why, "removal: {message}");
        assert_eq!(t.install(&paint, &[])["error"], why, "install: {message}");
        let look = t.look_at(&paint).unwrap_err();
        assert_eq!(look.message(), why, "look: {message}");
        let unused = t.run(t.service.clone().find_unused(())).unwrap_err();
        assert_eq!(unused.message(), why, "unused: {message}");
        let search = t.search("paint").unwrap_err();
        assert_eq!(search.message(), why, "search: {message}");
        t.check();
        assert_eq!(t.state()["error"], why, "check: {message}");
    }
}

#[test]
fn a_clock_set_back_does_not_stop_the_checks() {
    let t = Test::new("clock");
    t.check();
    let looks = t.fake.looks.get();
    // an hour is no reason to check again
    t.later(-1);
    t.tick();
    assert_eq!(t.fake.looks.get(), looks);
    t.later(-47);
    t.tick();
    assert!(t.fake.looks.get() > looks);
}

#[test]
fn automatic_updates_leave_running_apps_and_new_permissions() {
    let t = Test::new("auto");
    t.option("auto", json!(true));
    t.fake
        .refs
        .borrow_mut()
        .push((Scope::System, a_ref(true, "io.x.Three", true)));
    t.fake
        .with("io.x.One", |r| r.permissions = vec!["network".into()]);
    t.fake.running.borrow_mut().insert("io.x.Two".into());
    t.tick();
    assert_eq!(*t.fake.updated.borrow(), ["io.x.Three", "io.x.Mesa"]);
    let notices = t.notices();
    assert_eq!(
        (&notices[0]["apps"], &notices[0]["addons"]),
        (&json!(["One"]), &json!(0))
    );
    assert_eq!(
        (&notices[1]["auto"], &notices[1]["done"]),
        (&json!(true), &json!(["Three", "Add-ons"]))
    );
    // Two follows once it is closed, without a new check in between
    t.fake.running.borrow_mut().clear();
    t.tick();
    assert_eq!(t.fake.updated.borrow().last().unwrap(), "io.x.Two");
    let count = t.fake.updated.borrow().len();
    t.tick();
    assert_eq!(t.fake.updated.borrow().len(), count);
}

#[test]
fn a_game_started_meanwhile_puts_the_rest_off() {
    let t = Test::new("game");
    t.option("auto", json!(true));
    t.fake.game_in.set(Some(2)); // once before the check, once before the first item
    t.tick();
    assert_eq!(*t.fake.updated.borrow(), ["io.x.One"]);
    t.fake.game_in.set(None);
    t.tick();
    assert_eq!(
        *t.fake.updated.borrow(),
        ["io.x.One", "io.x.Two", "io.x.Mesa"]
    );
}

#[test]
fn a_failed_automatic_update_waits_for_the_next_check() {
    let t = Test::new("tried");
    t.option("auto", json!(true));
    for id in ["io.x.One", "io.x.Mesa"] {
        t.fake.with(id, |r| r.fails = "odd".into());
    }
    t.tick();
    t.tick();
    t.later(2);
    t.tick();
    assert_eq!(
        *t.fake.updated.borrow(),
        ["io.x.One", "io.x.Two", "io.x.Mesa"]
    );
    t.later(24);
    t.tick();
    assert_eq!(t.fake.updated.borrow().len(), 5);
}

#[test]
fn exactly_the_listed_addons_are_removed() {
    let t = Test::new("unused");
    t.fake.with("io.x.Mesa", |r| r.unused = true);
    // another branch of it is in use
    let mut old = a_ref(false, "io.x.Mesa", false);
    old.installed.branch = "old".into();
    t.fake.refs.borrow_mut().push((Scope::System, old));
    let find = || t.run(t.service.clone().find_unused(())).unwrap();
    assert_eq!(find()["state"]["unused"][0]["name"], "Mesa");
    let seen = vec!["system:io.x.Mesa/stable".to_owned()];
    let remove = |keys: &Vec<String>| t.run(t.service.clone().remove_unused((keys.clone(),)));
    assert!(remove(&vec![]).is_err());
    // another one became unused after the user looked
    let mut other = a_ref(false, "io.x.Other", false);
    other.unused = true;
    t.fake.refs.borrow_mut().push((Scope::System, other));
    assert!(remove(&seen).unwrap_err().message().contains("has changed"));
    assert_eq!(t.fake.refs.borrow().len(), 6);
    assert_eq!(t.state()["unused"].as_array().unwrap().len(), 2);
    assert!(remove(&seen).is_err());
    let both = vec![seen[0].clone(), "system:io.x.Other/stable".to_owned()];
    let answer = remove(&both).unwrap();
    assert_eq!(
        (&answer["removed"], &answer["freed"]),
        (&json!(2), &json!(14))
    );
    assert_eq!(answer["state"]["unused"], json!([]));
    assert_eq!(t.fake.refs.borrow().len(), 4);
}

#[test]
fn a_full_disk_keeps_the_settings() {
    let mut t = Test::new("full");
    t.option("interval", json!(6));
    fault::fail_after_bytes(0, fault::ENOSPC);
    let refused = t.run(t.service.clone().set_option(("interval".into(), json!(12))));
    fault::clear();
    assert!(
        refused
            .unwrap_err()
            .message()
            .contains("could not be saved")
    );
    assert_eq!(t.state()["settings"]["interval"], 6);
    t.restart();
    assert_eq!(t.state()["settings"]["interval"], 6);
}

#[test]
fn the_same_app_twice_is_told_apart() {
    let t = Test::new("twice");
    t.fake
        .refs
        .borrow_mut()
        .push((Scope::User, a_ref(true, "io.x.One", true)));
    t.check();
    let state = t.state();
    let ones: Vec<_> = state["apps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["name"] == "One")
        .collect();
    assert_eq!(ones.len(), 2);
    assert!(ones.iter().all(|a| a["both"] == true));
}

#[test]
fn progress_counts_what_is_downloaded() {
    let at = |step, percent| Progress {
        step,
        of: 2,
        percent,
    };
    assert_eq!(overall(&[1, 99], at(1, 100)), 1);
    assert_eq!(overall(&[1, 99], at(2, 50)), 50);
    assert_eq!(overall(&[1, 99], at(2, 100)), 100);
    assert_eq!(overall(&[], at(2, 0)), 50);
    assert_eq!(overall(&[0, 0], at(1, 50)), 25);
    assert_eq!(overall(&[u64::MAX, u64::MAX], at(2, 100)), 100);
    // only what is new is reported, and it never goes back
    let reported = RefCell::new(vec![]);
    let report = |percent| reported.borrow_mut().push(percent);
    let mut consent = Consent {
        id: "io.x.One",
        name: "One",
        accepted: &[],
        new: false,
        refused: None,
        sizes: vec![],
        percent: 0,
        report: &report,
    };
    let plan = Plan {
        steps: vec![step(Op::Update, "io.x.One"), step(Op::Update, "io.x.Base")],
        ..Plan::default()
    };
    assert!(consent.agree(&plan));
    for progress in [at(1, 50), at(1, 50), at(1, 0), at(2, 50)] {
        consent.progress(progress);
    }
    assert_eq!(*reported.borrow(), [0, 25, 75]);
}

#[test]
fn a_failed_update_is_tried_again_also_when_the_panel_is_opened_every_day() {
    let t = Test::new("again");
    t.option("auto", json!(true));
    t.fake.with("io.x.One", |r| r.fails = "odd".into());
    t.tick();
    t.fake.with("io.x.One", |r| r.fails = String::new());
    for _ in 0..2 {
        t.later(20);
        t.run(async {
            t.service.clone().check((true,)).await.unwrap();
            t.idle().await;
        });
        t.tick();
    }
    assert_eq!(t.fake.commit("io.x.One"), "new");
}

#[test]
fn a_failed_addon_is_not_tried_again_because_another_one_succeeded() {
    let t = Test::new("addon");
    t.option("auto", json!(true));
    let mut other = a_ref(false, "io.x.Other", true);
    other.fails = "odd".into();
    t.fake.refs.borrow_mut().push((Scope::System, other));
    t.tick();
    let count = t.fake.updated.borrow().len();
    t.notices();
    t.tick();
    assert_eq!(
        (t.fake.updated.borrow().len(), t.notices().len()),
        (count, 0)
    );
}

#[test]
fn the_release_is_packed_under_the_name_the_updater_looks_for() {
    let package: Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
    assert_eq!(package["decky"]["folder"], FOLDER);
}

#[test]
fn what_has_no_working_source_is_named_and_is_no_problem() {
    let t = Test::new("sourceless");
    let of = |app, id: &str| {
        let mut r = a_ref(app, id, true);
        r.installed.origin = "gone".into();
        r
    };
    t.fake.dead_sources.borrow_mut().insert("gone".into());
    t.fake.refs.borrow_mut().extend([
        (Scope::System, of(true, "io.x.Old")),
        (Scope::System, of(false, "io.x.Old.Locale")),
        (Scope::System, of(false, "io.x.Codecs")),
        (Scope::User, of(true, "io.x.Old")),
    ]);
    t.check();
    let state = t.state();
    let user = key("io.x.Old").replace("system:", "user:");
    let addon = format!("system:runtime/io.x.Codecs/{ARCH}/stable");
    assert_eq!(
        state["unreachable"],
        json!([
            {"key": key("io.x.Old"), "name": "Old (system)", "source": "gone"},
            {"key": addon, "name": "Codecs", "source": "gone"},
            {"key": user, "name": "Old (user)", "source": "gone"},
        ])
    );
    // the rest is known, and nobody is warned for good
    assert_eq!(t.names("apps"), ["One", "Two"]);
    assert_eq!(
        (&state["problems"], &state["error"], &state["checked_at"]),
        (&json!([]), &json!(""), &json!(1_800_000_000))
    );
    assert_eq!(*t.fake.asked.borrow(), ["lab"]);
    // an add-on in both installations needs telling apart as well
    let codecs = (Scope::User, of(false, "io.x.Codecs"));
    t.fake.refs.borrow_mut().push(codecs);
    t.check();
    assert_eq!(
        t.names("unreachable"),
        [
            "Old (system)",
            "Codecs (system)",
            "Old (user)",
            "Codecs (user)"
        ]
    );
    // it works again
    t.fake.dead_sources.borrow_mut().clear();
    t.check();
    assert_eq!(t.state()["unreachable"], json!([]));
}

#[test]
fn sources_that_cannot_be_read_fail_the_check() {
    let t = Test::new("sources");
    t.fake.unreadable.set(true);
    t.check();
    let state = t.state();
    assert!(!state["error"].as_str().unwrap().is_empty());
    assert_eq!(state["checked_at"], 0);
}

#[test]
fn an_app_with_an_update_is_not_named_as_sourceless() {
    let t = Test::new("planned");
    t.fake.dead_sources.borrow_mut().insert("gone".into());
    let mut app = a_ref(true, "io.x.Old", false);
    app.installed.origin = "gone".into();
    // its translations come from a source that works
    let locale = a_ref(false, "io.x.Old.Locale", true);
    let both = [(Scope::System, app), (Scope::System, locale)];
    t.fake.refs.borrow_mut().extend(both);
    t.check();
    assert_eq!(t.names("apps"), ["Old", "One", "Two"]);
    assert_eq!(t.state()["unreachable"], json!([]));
}

#[test]
fn what_was_not_asked_does_not_make_a_silent_check_a_good_one() {
    // the app without a source is next to the silent ones, or alone in the other installation
    for (name, scope) in [("same", Scope::System), ("alone", Scope::User)] {
        let t = Test::new(name);
        t.fake.refs.borrow_mut().pop(); // the user's only app
        t.fake.dead_sources.borrow_mut().insert("gone".into());
        let mut app = a_ref(true, "io.x.Old", false);
        app.installed.origin = "gone".into();
        t.fake.refs.borrow_mut().push((scope, app));
        for id in ["io.x.One", "io.x.Two", "io.x.Mesa"] {
            t.fake.with(id, |r| r.silent = true);
        }
        t.tick();
        let state = t.state();
        let error = state["error"].as_str().unwrap();
        assert!(error.contains("No answer from lab"), "{name}: {error}");
        // so it is repeated soon
        for id in ["io.x.One", "io.x.Two", "io.x.Mesa"] {
            t.fake.with(id, |r| r.silent = false);
        }
        t.later(1);
        t.tick();
        assert_eq!(t.names("apps"), ["One", "Two"], "{name}");
        // with nobody to ask there is no error either
        t.fake.dead_sources.borrow_mut().insert("lab".into());
        t.check();
        assert_eq!(t.state()["error"], "");
        assert_eq!(t.state()["unreachable"].as_array().unwrap().len(), 4);
    }
}

#[test]
fn nothing_to_update_without_a_working_source_is_no_success() {
    let t = Test::new("source-lost");
    let mut codecs = a_ref(false, "io.x.Codecs", true);
    codecs.installed.origin = "gone".into();
    t.fake
        .with("io.x.One", |r| r.installed.origin = "gone".into());
    t.fake.with("io.x.Mesa", |r| r.offer = None);
    t.fake.refs.borrow_mut().push((Scope::System, codecs));
    t.check();
    // since that check one source has gone, and Two was updated by something else
    t.fake.dead_sources.borrow_mut().insert("gone".into());
    t.fake.with("io.x.Two", |r| r.offer = None);
    t.update(&[&key("io.x.One"), &key("io.x.Two"), ADDONS])
        .unwrap();
    let results = t.state()["results"].clone();
    let result = |at: usize| (results[at]["ok"].clone(), results[at]["error"].clone());
    let lost = "It has no working source.";
    assert_eq!(result(0), (json!(false), json!(lost)));
    assert_eq!(result(1), (json!(true), json!("")));
    let addons = format!("Not in place: Codecs. {lost}");
    assert_eq!(result(2), (json!(false), json!(addons)));
    assert!(t.fake.updated.borrow().is_empty());
}

#[test]
fn nothing_to_update_with_unreadable_sources_is_no_success() {
    let t = Test::new("source-unread");
    t.check();
    for id in ["io.x.One", "io.x.Mesa"] {
        t.fake.with(id, |r| r.offer = None);
    }
    t.fake.unreadable.set(true);
    t.update(&[&key("io.x.One"), ADDONS]).unwrap();
    let results = t.state()["results"].clone();
    assert_eq!(
        (&results[0]["ok"], &results[1]["ok"]),
        (&json!(false), &json!(false))
    );
    // nobody knows what is not in place, so nothing is named
    let error = results[1]["error"].as_str().unwrap();
    assert!(!error.contains("Not in place"), "{error}");
}

#[test]
fn addons_of_several_sources_are_told_apart() {
    let lost = "Not in place: Codecs. It has no working source.";
    let odd = "Flatpak says: Flatpak's list of sources is not understood";
    for (name, unreadable, fails, expected) in [
        ("lost", false, "", lost.to_owned()),
        (
            "lost-and-failed",
            false,
            "odd",
            format!("{lost} Not in place: Mesa. Flatpak says: odd"),
        ),
        // Mesa is done, so the result still says what is certain
        (
            "unread",
            true,
            "",
            format!("Not in place: Codecs, Other. {odd}"),
        ),
    ] {
        let t = Test::new(name);
        let addon = |id: &str, source: &str| {
            let mut r = a_ref(false, id, true);
            r.installed.origin = source.into();
            (Scope::System, r)
        };
        let more = [addon("io.x.Codecs", "gone"), addon("io.x.Other", "lab")];
        t.fake.refs.borrow_mut().extend(more);
        t.check();
        // since then one source has gone, and Other was updated by something else
        t.fake.dead_sources.borrow_mut().insert("gone".into());
        t.fake.with("io.x.Other", |r| r.offer = None);
        t.fake.with("io.x.Mesa", |r| r.fails = fails.into());
        t.fake.unreadable.set(unreadable);
        t.update(&[ADDONS]).unwrap();
        assert_eq!(*t.fake.updated.borrow(), ["io.x.Mesa"]);
        assert_eq!(t.state()["results"][0]["error"], expected, "{name}");
        assert_eq!(t.state()["results"][0]["ok"], false);
    }
}

fn listed(name: &str, description: &str) -> Listed {
    Listed {
        full_ref: format!("app/io.x.{name}/{ARCH}/stable"),
        source: "lab".into(),
        name: name.into(),
        description: description.into(),
        version: "3".into(),
        size: 5,
    }
}

/// The console of the other tests, with a source that has three more apps.
fn shop(name: &str) -> Test {
    let t = Test::new(name);
    let apps = [
        listed("Repaint", "Colours for walls"),
        listed("Paint", "A photo editor"),
        listed("Viewer", "Shows a photo, next to Paint"),
    ];
    *t.fake.shop.borrow_mut() = apps.map(|app| (Scope::System, app)).into();
    t
}

#[test]
fn a_search_finds_every_word_and_puts_names_first() {
    let t = shop("search");
    assert_eq!(t.found("paint"), ["Paint", "Repaint", "Viewer"]);
    assert_eq!(t.found("  PHOTO  editor "), ["Paint"]);
    assert_eq!(t.found("io.x.view"), ["Viewer"]);
    assert!(t.found("paint nothing").is_empty());
    assert!(t.found(&"x".repeat(200)).is_empty());
    for text in ["", "  ", &"x".repeat(201)] {
        assert!(t.search(text).unwrap_err().is_refusal());
    }
    // read once for both installations, and again when it is old
    assert_eq!(t.fake.read.get(), 2);
    t.later(1);
    t.found("paint");
    assert_eq!(t.fake.read.get(), 4);
    t.later(1);
    t.tick();
    assert!(t.service.catalog.borrow().is_none());
}

#[test]
fn an_app_for_both_installations_is_one_result() {
    let t = shop("places");
    let paint = (Scope::User, listed("Paint", "A photo editor"));
    t.fake.shop.borrow_mut().push(paint);
    let found = t.search("editor").unwrap();
    assert_eq!(found["items"].as_array().unwrap().len(), 1);
    let places = &found["items"][0]["places"];
    assert_eq!(
        *places,
        json!([{"key": key("io.x.Paint"), "scope": "system", "source": "lab"},
            {"key": key("io.x.Paint").replace("system:", "user:"), "scope": "user", "source": "lab"}])
    );
}

#[test]
fn too_many_results_are_counted() {
    let t = shop("many");
    let many = (0..50).map(|n| (Scope::User, listed(&format!("Game{n}"), "")));
    t.fake.shop.borrow_mut().extend(many);
    let found = t.search("game").unwrap();
    assert_eq!(found["items"].as_array().unwrap().len(), MOST_FOUND);
    assert_eq!(found["more"], 50 - MOST_FOUND);
}

#[test]
fn a_catalogue_that_is_not_whole_says_so_and_is_read_again() {
    let t = shop("closed");
    *t.fake.closed.borrow_mut() = Scope::ALL.map(|scope| (scope, "lab")).into();
    let e = t.search("paint").unwrap_err();
    assert!(e.message().contains("internet connection"));
    *t.fake.closed.borrow_mut() = vec![(Scope::User, "lab")];
    let found = t.search("paint").unwrap();
    assert_eq!(found["items"].as_array().unwrap().len(), 3);
    let problem = found["problem"].as_str().unwrap();
    assert!(problem.starts_with("Not searched: lab. ") && problem.contains("internet connection"));
    t.fake.closed.borrow_mut().clear();
    let read = t.fake.read.get();
    assert_ne!(t.search("paint").unwrap()["problem"], ""); // the next word is not kept waiting
    assert_eq!(t.fake.read.get(), read);
    t.fake.now.set(t.fake.now.get() + FRESH_PART);
    assert_eq!(t.search("paint").unwrap()["problem"], "");
    // nothing at all is no "nothing found"
    let t = Test::new("no-source");
    let problem = t.search("paint").unwrap()["problem"].clone();
    assert!(problem.as_str().unwrap().contains("no source"));
    t.fake.missing.set(true);
    t.later(1);
    assert_eq!(t.search("paint").unwrap_err().message(), MISSING);
}

#[test]
fn an_app_is_installed_with_the_permissions_that_were_shown() {
    let t = shop("install");
    t.found("paint");
    let paint = key("io.x.Paint");
    *t.fake.asks.borrow_mut() = vec!["network".into(), "file access: home".into()];
    let offer = t.look_at(&paint).unwrap();
    assert_eq!(
        offer["permissions"],
        json!(["network", "file access: home"])
    );
    assert_eq!(offer["size"], 1_000_000);
    assert!(!t.names("installed").contains(&"Paint".into())); // only looked
    // it wants more than it did a moment ago
    for shown in [&["network"][..], &[]] {
        let done = t.install(&paint, shown);
        assert_eq!(done["ok"], false);
        assert!(done["error"].as_str().unwrap().contains("more permissions"));
    }
    t.notices();
    let done = t.install(&paint, &["network", "file access: home"]);
    assert_eq!(
        (&done["ok"], &done["kind"], &done["name"]),
        (&json!(true), &json!("install"), &json!("Paint"))
    );
    assert!(t.names("installed").contains(&"Paint".into()));
    let notices = t.notices();
    assert_eq!(notices[0]["what"], "install");
    assert_eq!(notices[0]["keys"], json!([paint]));
    // and not once more
    assert!(
        t.look_at(&paint)
            .unwrap_err()
            .message()
            .contains("already installed")
    );
    let mut t = t;
    t.restart();
    assert!(t.names("installed").contains(&"Paint".into()));
}

#[test]
fn an_installation_that_is_not_plain_is_refused() {
    let t = shop("odd-install");
    let paint = key("io.x.Paint");
    *t.fake.extra.borrow_mut() = Some(step(Op::Remove, "io.x.One"));
    assert!(t.look_at(&paint).unwrap_err().is_refusal());
    assert_eq!(t.install(&paint, &[])["ok"], false);
    // nor is one that installs something else
    let plan = Plan {
        steps: vec![step(Op::Install, "io.x.Codecs")],
        ..Plan::default()
    };
    assert!(!installs(&plan, "io.x.Paint"));
    // a part that does not come is no failure of the app
    *t.fake.extra.borrow_mut() = Some(step(Op::Install, "io.x.Codecs"));
    let done = t.install(&paint, &[]);
    assert_eq!(
        (&done["ok"], &done["partial"]),
        (&json!(false), &json!(true))
    );
    // no such app, source or place
    *t.fake.extra.borrow_mut() = None;
    for (key, source) in [
        (key("io.x.Viewer"), "other"),
        (key("io.x.Viewer"), "--from"),
        ("system:runtime/io.x.Viewer/x86_64/stable".into(), "lab"),
        ("io.x.Viewer".into(), "lab"),
    ] {
        let call = t.service.clone().look_at((key, source.into()));
        assert!(t.run(call).unwrap_err().message().contains("not offered"));
    }
    *t.fake.stuck.borrow_mut() = "error: No space left on device".into();
    let done = t.install(&key("io.x.Viewer"), &[]);
    assert!(done["error"].as_str().unwrap().contains("free space"));
    assert_eq!(done["partial"], false);
}

#[test]
fn an_app_is_removed_only_while_it_is_closed() {
    let t = Test::new("uninstall");
    t.check();
    let one = key("io.x.One");
    t.fake.running.borrow_mut().insert("io.x.One".into());
    let done = t.uninstall(&one);
    assert!(done["error"].as_str().unwrap().contains("Close it"));
    assert!(t.names("installed").contains(&"One".into()));
    t.fake.running.borrow_mut().clear();
    t.notices();
    let done = t.uninstall(&one);
    assert_eq!(
        (&done["ok"], &done["kind"]),
        (&json!(true), &json!("uninstall"))
    );
    // its update is gone with it, the others stay
    assert_eq!(t.names("apps"), ["Two"]);
    assert!(!t.names("installed").contains(&"One".into()));
    assert_eq!(t.notices()[0]["keys"], json!([one]));
    let call = t.service.clone().uninstall((one,));
    assert!(t.run(call).unwrap_err().message().contains("not installed"));
}

#[test]
fn a_removal_takes_nothing_but_what_goes_with_the_app() {
    let t = Test::new("odd-uninstall");
    t.check();
    *t.fake.extra.borrow_mut() = Some(step(Op::Install, "io.x.New"));
    assert_eq!(t.uninstall(&key("io.x.One"))["ok"], false);
    assert!(t.names("installed").contains(&"One".into()));
    *t.fake.extra.borrow_mut() = Some(step(Op::Remove, "io.x.One.Locale"));
    assert_eq!(t.uninstall(&key("io.x.One"))["ok"], true);
}

#[test]
fn an_app_removed_elsewhere_leaves_the_list() {
    let t = Test::new("elsewhere");
    t.check();
    t.fake
        .refs
        .borrow_mut()
        .retain(|(_, r)| r.installed.id != "io.x.One");
    let done = t.uninstall(&key("io.x.One"));
    assert!(
        done["error"]
            .as_str()
            .unwrap()
            .contains("not installed any more")
    );
    assert!(!t.names("installed").contains(&"One".into()));
    assert_eq!(t.names("apps"), ["Two"]);
}

#[test]
fn a_source_that_does_not_answer_hides_no_other_one() {
    let t = shop("one-closed");
    let mut beta = a_ref(true, "io.x.Beta", false);
    beta.installed.origin = "beta".into();
    t.fake.refs.borrow_mut().push((Scope::System, beta));
    *t.fake.closed.borrow_mut() = vec![(Scope::System, "beta")];
    let found = t.search("editor").unwrap();
    assert_eq!(found["items"][0]["name"], "Paint");
    let problem = found["problem"].as_str().unwrap();
    assert!(problem.starts_with("Not searched: beta. "), "{problem}");
    // each is named once, also when it is in both installations
    let mut more = a_ref(true, "io.x.Gamma", false);
    more.installed.origin = "gamma".into();
    t.fake.refs.borrow_mut().push((Scope::System, more));
    *t.fake.closed.borrow_mut() = Scope::ALL
        .into_iter()
        .flat_map(|scope| [(scope, "beta"), (scope, "gamma")])
        .collect();
    t.fake.now.set(t.fake.now.get() + FRESH_PART);
    let problem = t.search("editor").unwrap()["problem"].clone();
    let problem = problem.as_str().unwrap();
    assert!(
        problem.starts_with("Not searched: beta, gamma. "),
        "{problem}"
    );
}

#[test]
fn branches_of_one_app_are_told_apart() {
    let t = shop("branches");
    let mut old = listed("Paint", "A photo editor");
    old.full_ref = format!("app/io.x.Paint/{ARCH}/old");
    t.fake.shop.borrow_mut().push((Scope::System, old));
    assert_eq!(t.found("editor"), ["Paint (old)", "Paint (stable)"]);
    let done = t.install(&key("io.x.Paint"), &[]);
    assert_eq!(done["name"], "Paint (stable)");
    // alone it needs no more than its name
    assert!(t.names("installed").contains(&"Paint".into()));
    let mut beta = a_ref(true, "io.x.One", true);
    beta.installed.branch = "beta".into();
    t.fake.refs.borrow_mut().push((Scope::System, beta));
    t.check();
    for list in ["installed", "apps"] {
        let names = t.names(list);
        for name in ["One (beta)", "One (stable)", "Two"] {
            assert!(names.contains(&name.into()), "{list}: {names:?}");
        }
    }
    let done = t.uninstall(&key("io.x.One"));
    assert_eq!(
        (&done["ok"], &done["name"]),
        (&json!(true), &json!("One (stable)"))
    );
}

#[test]
fn an_app_from_old_results_keeps_its_name() {
    let t = shop("old-results");
    t.found("paint");
    t.later(1);
    t.tick();
    assert!(t.service.catalog.borrow().is_none());
    assert_eq!(t.install(&key("io.x.Paint"), &[])["name"], "Paint");
}

#[test]
fn what_is_said_of_the_rest_is_new_after_an_installation_and_a_removal() {
    let t = shop("after");
    t.check();
    assert_eq!(t.state()["addons"][0]["items"][0]["name"], "Mesa");
    // Flatpak updates the runtime of a new app with it
    t.fake.with("io.x.Mesa", |r| {
        r.installed.commit = "new".into();
        r.offer = None;
    });
    assert_eq!(t.install(&key("io.x.Paint"), &[])["ok"], true);
    assert_eq!(t.state()["addons"], json!([]));
    t.fake.with("io.x.One", |r| r.broken = true);
    t.check();
    assert!(t.state()["problems"][0].as_str().unwrap().contains("One"));
    assert_eq!(t.uninstall(&key("io.x.One"))["ok"], true);
    assert_eq!(t.state()["problems"], json!([]));
    // without a network a removal is no reason to say that nothing could be checked
    t.fake.offline.set(true);
    let looks = t.fake.looks.get();
    assert_eq!(t.uninstall(&key("io.x.Two"))["ok"], true);
    assert_eq!(t.fake.looks.get(), looks);
}

#[test]
fn a_branch_that_cannot_be_checked_hides_no_other_one() {
    let t = Test::new("broken-branch");
    let mut beta = a_ref(true, "io.x.One", true);
    beta.installed.branch = "beta".into();
    beta.broken = true;
    t.fake.refs.borrow_mut().push((Scope::System, beta));
    t.check();
    assert_eq!(t.names("apps"), ["One (stable)", "Two"]);
    let problem = t.state()["problems"][0].clone();
    let problem = problem.as_str().unwrap();
    assert!(problem.starts_with("One (beta) could not"), "{problem}");
    // nor is it called by the same name when its source is gone
    {
        let mut refs = t.fake.refs.borrow_mut();
        let beta = &mut refs.last_mut().unwrap().1;
        beta.broken = false;
        beta.installed.origin = "gone".into();
    }
    t.fake.dead_sources.borrow_mut().insert("gone".into());
    t.check();
    assert_eq!(t.names("unreachable"), ["One (beta)"]);
}
