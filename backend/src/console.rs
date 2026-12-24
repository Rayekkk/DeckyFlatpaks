// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! The console: the only place that runs `flatpak`, and what else the plugin asks the system.
//!
//! - The system installation is handled as root, the user's as that user: root would leave files there the user cannot
//!   change.
//! - A transaction runs on a pseudo terminal. Only then does Flatpak show everything it is about to do (with a runtime the
//!   new version needs, translations and new permissions) and wait for an answer, so what is agreed to is what runs.
//! - `flatpak` survives being stopped at any moment: a new version is put in place in one step.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use dk::Error;

use crate::parse::{Installed, Listed, Offer, Plan, Progress};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    System,
    User,
}

impl Scope {
    pub const ALL: [Self; 2] = [Self::System, Self::User];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
        }
    }
}

/// How a transaction ended.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// What Flatpak showed before it asked; empty when it found nothing to do.
    pub plan: Plan,
    /// It got as far as asking, or said there is nothing to do. Without either its answer means nothing.
    pub understood: bool,
    /// The caller agreed and Flatpak ended well.
    pub finished: bool,
    pub errors: String,
}

/// The error of a program that is not installed.
pub const NO_FLATPAK: &str = "NoFlatpak";
/// Nothing was heard until the time was up.
#[cfg(unix)]
const SILENT: &str = "Silent";

/// Agrees to a plan or not; hears how far it is.
pub trait Watcher {
    fn agree(&mut self, plan: &Plan) -> bool;
    fn progress(&mut self, _progress: Progress) {}
}

/// Only looks.
pub struct Look;

impl Watcher for Look {
    fn agree(&mut self, _plan: &Plan) -> bool {
        false
    }
}

pub trait Console {
    /// Seconds since 1970.
    fn now(&self) -> i64;
    /// A game or another app started from Steam runs.
    async fn game(&self) -> bool;
    /// There is a way out to a network.
    fn online(&self) -> bool;
    fn exists(&self, scope: Scope) -> bool;
    /// The program itself is there.
    fn has_flatpak(&self) -> bool;
    async fn list(&self, scope: Scope) -> Result<Vec<Installed>, Error>;
    /// The names of the sources that can be asked: not removed, switched off or without an address.
    async fn sources(&self, scope: Scope) -> Result<BTreeSet<String>, Error>;
    /// The updates `remote` has, also those Flatpak was told to hold back. Without a version where it is not known.
    async fn offers(&self, scope: Scope, remote: &str) -> Result<Vec<Offer>, Error>;
    /// Every app `remote` has for this console.
    async fn catalog(&self, scope: Scope, remote: &str) -> Result<Vec<Listed>, Error>;
    async fn has_masks(&self, scope: Scope) -> Result<bool, Error>;
    /// The ids of the running apps, of both installations.
    async fn running(&self) -> Result<BTreeSet<String>, Error>;
    /// Updates `refs` (none: everything) once `watcher` agrees.
    async fn update(
        &self,
        scope: Scope,
        refs: &[String],
        watcher: &mut dyn Watcher,
    ) -> Result<Outcome, Error>;
    /// Installs an app of `source` once `watcher` agrees.
    async fn install(
        &self,
        scope: Scope,
        source: &str,
        full_ref: &str,
        watcher: &mut dyn Watcher,
    ) -> Result<Outcome, Error>;
    /// Removes an app once `watcher` agrees. Flatpak does it also while the app runs, and leaves the app's data.
    async fn uninstall(
        &self,
        scope: Scope,
        full_ref: &str,
        watcher: &mut dyn Watcher,
    ) -> Result<Outcome, Error>;
    /// Removes the add-ons nothing uses once `watcher` agrees.
    async fn remove_unused(
        &self,
        scope: Scope,
        watcher: &mut dyn Watcher,
    ) -> Result<Outcome, Error>;
}

/// The real one.
pub struct System {
    pub program: PathBuf,
    pub proc: PathBuf,
    pub system_dir: PathBuf,
    /// Where the console's language is set.
    pub locale: PathBuf,
    pub home: PathBuf,
    /// Longest wait for an answer that needs no or little network.
    pub reading: Duration,
    /// Flatpak shows its plan within this time, also with a slow source.
    pub patience: Duration,
    /// Longest silence of a running transaction. Unpacking a large app says nothing for minutes on a slow card.
    pub silence: Duration,
    /// More of the environment, for the tests' own installations.
    pub extra: Vec<(&'static str, PathBuf)>,
}

impl System {
    pub fn new(home: PathBuf) -> Self {
        Self {
            program: dk::process::host_path("/usr/bin/flatpak").into(),
            proc: "/proc".into(),
            system_dir: "/var/lib/flatpak".into(),
            locale: "/etc/locale.conf".into(),
            home,
            reading: Duration::from_secs(120),
            patience: Duration::from_secs(180),
            silence: Duration::from_secs(600),
            extra: vec![],
        }
    }

    fn user_dir(&self) -> PathBuf {
        self.home.join(".local/share/flatpak")
    }
}

/// The app Steam started (blocking). Its reaper names the app outside any container; the environment is the fallback.
fn game_in(proc: &std::path::Path) -> bool {
    let processes: Vec<PathBuf> = std::fs::read_dir(proc)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().parse::<u32>().is_ok())
        .map(|e| e.path())
        .collect();
    [("cmdline", "AppId="), ("environ", "SteamAppId=")]
        .iter()
        .any(|(file, key)| {
            processes.iter().any(|process| {
                // a process that has ended meanwhile is skipped
                let data = std::fs::read(process.join(file)).unwrap_or_default();
                data.split(|b| *b == 0).any(|item| {
                    item.strip_prefix(key.as_bytes()).is_some_and(|id| {
                        !id.is_empty() && id != b"0" && id.iter().all(u8::is_ascii_digit)
                    })
                })
            })
        })
}

/// A default route, IPv4 or IPv6.
fn online_in(proc: &std::path::Path) -> bool {
    let table =
        |name: &str| std::fs::read_to_string(proc.join("net").join(name)).unwrap_or_default();
    let v4 = table("route").lines().any(|line| {
        let cells: Vec<&str> = line.split_whitespace().collect();
        cells.get(1) == Some(&"00000000") && cells.get(7) == Some(&"00000000")
    });
    v4 || table("ipv6_route").lines().any(|line| {
        let cells: Vec<&str> = line.split_whitespace().collect();
        cells
            .first()
            .is_some_and(|to| to.bytes().all(|b| b == b'0'))
            && cells.get(1) == Some(&"00")
            && cells.last().is_some_and(|device| *device != "lo")
    })
}

#[cfg(unix)]
mod run {
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::fs::File;
    use std::io::Write;
    use std::os::fd::OwnedFd;
    use std::os::unix::fs::MetadataExt;
    use std::path::PathBuf;
    use std::process::Stdio;
    use std::rc::Rc;
    use std::time::Duration;

    use dk::Error;
    use dk::plugin::warn;
    use nix::fcntl::{FcntlArg, FdFlag, fcntl};
    use nix::pty::{OpenptyResult, Winsize, openpty};
    use nix::sys::signal::{Signal, kill};
    use nix::sys::termios::{SetArg, cfmakeraw, tcgetattr, tcsetattr};
    use nix::unistd::{Pid, geteuid};
    use tokio::io::{AsyncRead, AsyncReadExt};
    use tokio::net::unix::pipe::Receiver;
    use tokio::process::{Child, Command};
    use tokio::time::{Instant, timeout, timeout_at};

    use super::{Console, NO_FLATPAK, Outcome, SILENT, Scope, System, Watcher, game_in, online_in};
    use crate::parse::{
        GARBLED, Installed, Listed, Offer, Prompt, clean, has_foreign_words, parse_catalog,
        parse_list, parse_masks, parse_offers, parse_plan, parse_progress, parse_prompt,
        parse_running, parse_sources, says_nothing_to_do,
    };

    /// How long a stopped `flatpak` gets to end by itself, and the last of its warnings to come.
    const END: Duration = Duration::from_secs(5);
    /// More than Flatpak ever prints before it asks; a list this long is not taken.
    const MOST: usize = 16 * 1024 * 1024;
    /// So wide that Flatpak never breaks a line.
    const COLUMNS: u16 = 30_000;
    /// A question is the last thing Flatpak prints before it waits. Text of a source that only looks like one goes on.
    const QUIET: Duration = Duration::from_millis(200);
    /// Everything `LC_ALL` stands for.
    const CATEGORIES: [&str; 12] = [
        "LC_ADDRESS",
        "LC_COLLATE",
        "LC_CTYPE",
        "LC_IDENTIFICATION",
        "LC_MEASUREMENT",
        "LC_MESSAGES",
        "LC_MONETARY",
        "LC_NAME",
        "LC_NUMERIC",
        "LC_PAPER",
        "LC_TELEPHONE",
        "LC_TIME",
    ];

    impl System {
        /// `flatpak` for this installation, with a clean environment and as the right user.
        fn command(&self, scope: Scope) -> Result<Command, Error> {
            let mut command = Command::new(&self.program);
            command
                .env_clear()
                .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
                .env("LC_ALL", "C.UTF-8")
                .env("TERM", "dumb")
                .env("FLATPAK_FANCY_OUTPUT", "0")
                .current_dir("/")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            let root = geteuid().is_root();
            match scope {
                Scope::System => {
                    command.env(
                        "HOME",
                        if root {
                            "/root".into()
                        } else {
                            self.home.clone()
                        },
                    );
                    // Whose apps may need the system's runtimes. Without it Flatpak asks only about root's own, and
                    // would call a runtime unused that an app of the user runs on. It only reads there.
                    if self.exists(Scope::User) {
                        command.env("FLATPAK_USER_DIR", self.user_dir());
                    }
                }
                Scope::User => {
                    let owner = std::fs::metadata(&self.home)?;
                    if root && owner.uid() != 0 {
                        // also drops root's supplementary groups
                        command.uid(owner.uid()).gid(owner.gid());
                    }
                    command.env("HOME", &self.home);
                    let runtime = PathBuf::from(format!("/run/user/{}", owner.uid()));
                    if runtime.is_dir() {
                        command.env("XDG_RUNTIME_DIR", runtime);
                    }
                }
            }
            command.envs(self.extra.iter().cloned());
            dk::sys::die_with_plugin(&mut command);
            Ok(command)
        }

        /// The language to name to Flatpak, only when it knows none for the user's installation. It would take the
        /// translations of all languages then, hundreds of megabytes for each runtime.
        async fn missing_language(&self, scope: Scope) -> Option<String> {
            if scope == Scope::System {
                return None; // it asks the system there
            }
            let languages = self.read(scope, &["config", "--user", "--list"]).await;
            let languages = languages.inspect_err(|e| warn!("languages not read: {}", e.shown()));
            let known = String::from_utf8_lossy(&languages.ok()?).into_owned();
            if !known
                .lines()
                .any(|l| l == "languages: *unset* (default: *all*)")
            {
                return None;
            }
            let system = std::fs::read_to_string(&self.locale).unwrap_or_default();
            let mut lines = system.lines().filter_map(|line| line.strip_prefix("LANG="));
            let language = lines
                .next_back()
                .unwrap_or_default()
                .trim_matches(['"', '\'']);
            Some(match language {
                "" | "C" | "POSIX" | "C.UTF-8" => "en_US.UTF-8".into(),
                language => language.into(),
            })
        }

        /// A command that only reads; its output.
        async fn read(&self, scope: Scope, args: &[&str]) -> Result<Vec<u8>, Error> {
            self.read_within(self.reading, scope, args).await
        }

        async fn read_within(
            &self,
            limit: Duration,
            scope: Scope,
            args: &[&str],
        ) -> Result<Vec<u8>, Error> {
            let mut command = self.command(scope)?;
            command.args(args);
            let mut child = command.spawn().map_err(started)?;
            let (out, err) = (child.stdout.take(), child.stderr.take());
            let (printed, errors) = (RefCell::default(), RefCell::default());
            let ended = timeout(limit, async {
                tokio::join!(drain(out, &printed), drain(err, &errors));
                child.wait().await
            })
            .await;
            let Ok(status) = ended else {
                stop(&mut child).await;
                return Err(Error::new(
                    SILENT,
                    format!("flatpak {} took too long", args[0]),
                ));
            };
            if !status?.success() {
                return Err(Error::other(
                    String::from_utf8_lossy(&errors.take()).into_owned(),
                ));
            }
            Ok(printed.take())
        }

        /// Brings the local copy of the source's catalogue up to date; whether it worked. The names, descriptions and
        /// versions of its apps are only there, and neither a plan nor `remote-ls` refreshes it. Also how
        /// long to wait for the source's next, small answer: one that ran out of time is slow, or says nothing at all.
        async fn refresh(&self, scope: Scope, remote: &str) -> (bool, Duration) {
            let place = format!("--{}", scope.as_str());
            let args = [
                "update",
                &place,
                "--appstream",
                "--noninteractive",
                "--",
                remote,
            ];
            let done = self.read(scope, &args).await;
            let Err(e) = done else {
                return (true, self.reading);
            };
            let why = clean(e.message());
            warn!("catalogue of {remote} not refreshed: {why}");
            let slow = e.name() == SILENT;
            (false, self.reading / if slow { 4 } else { 1 })
        }

        /// Runs `args` on a pseudo terminal and answers its questions.
        async fn transaction(
            &self,
            scope: Scope,
            args: &[String],
            watcher: &mut dyn Watcher,
        ) -> Result<Outcome, Error> {
            let (mut terminal, mut answers, theirs) = terminal()?;
            let mut command = self.command(scope)?;
            if let Some(language) = self.missing_language(scope).await {
                // its words stay English
                command.env_remove("LC_ALL").env("LANG", language);
                command.envs(CATEGORIES.map(|category| (category, "C.UTF-8")));
            }
            command
                .args(args)
                .stdin(Stdio::from(theirs.try_clone()?))
                .stdout(Stdio::from(theirs));
            let mut child = command.spawn().map_err(started)?;
            drop(command); // with our copies of its side open the terminal would never end
            let errors = Rc::new(RefCell::default());
            let (stderr, kept) = (child.stderr.take(), errors.clone());
            let mut drained = tokio::task::spawn_local(async move { drain(stderr, &kept).await });

            let mut outcome = Outcome::default();
            let mut agreed = false;
            let mut asked = false; // whether to go on: then there was something to do, whatever the text says
            let mut garbled = false;
            let mut text = String::new(); // what was printed, once agreed only the unfinished line
            let mut pending = vec![]; // the bytes of a character that has not come whole
            let mut deadline = Instant::now() + self.patience;
            let mut question = None;
            loop {
                let mut buffer = [0; 16 * 1024];
                let until = question.map_or(deadline, |_| Instant::now() + QUIET);
                let read = match (
                    timeout_at(until, read(&mut terminal, &mut buffer)).await,
                    question.take(),
                ) {
                    (Ok(read), _) => read?,
                    (Err(_), Some(prompt)) => {
                        let answer = match prompt {
                            Prompt::Answer(answer) => answer,
                            Prompt::Proceed if agreed => "n",
                            Prompt::Proceed => {
                                asked = true;
                                let plan = parse_plan(&text);
                                garbled = plan.garbled || plan.steps.is_empty();
                                outcome.understood = !garbled;
                                if outcome.understood {
                                    outcome.plan = plan;
                                    agreed = watcher.agree(&outcome.plan);
                                }
                                if agreed {
                                    text.clear();
                                    deadline = Instant::now() + self.silence;
                                }
                                if agreed { "y" } else { "n" }
                            }
                        };
                        if let Err(e) = answers.write_all(format!("{answer}\n").as_bytes()) {
                            warn!("no answer given to flatpak: {e}"); // it has just ended: the next read says so
                        }
                        text.push('\n'); // the answer ends the question's line, so it is not asked again
                        continue;
                    }
                    // it has answered, and only refreshes its catalogue of apps now
                    (Err(_), None)
                        if !asked && says_nothing_to_do(&text) && !has_foreign_words(&text) =>
                    {
                        stop(&mut child).await;
                        break;
                    }
                    (Err(_), None) => {
                        stop(&mut child).await;
                        return Err(Error::refusal(if agreed {
                            "The download made no progress for a long time and was stopped. Check the internet connection and try again."
                        } else {
                            "The source did not answer in time. Check the internet connection and try again."
                        }));
                    }
                };
                if read == 0 {
                    break;
                }
                pending.extend_from_slice(&buffer[..read]);
                text.push_str(&take_text(&mut pending));
                if agreed {
                    deadline = Instant::now() + self.silence;
                    let whole = text.rfind('\n').map_or(0, |at| at + 1);
                    for line in text[..whole].lines() {
                        if let Some(progress) = parse_progress(line) {
                            watcher.progress(progress);
                        }
                    }
                    text.drain(..whole);
                }
                if text.len() > MOST {
                    stop(&mut child).await;
                    return Err(Error::other("Flatpak printed too much"));
                }
                question = parse_prompt(&text);
            }
            let status = match timeout(self.silence, child.wait()).await {
                Ok(status) => status?,
                Err(_) => {
                    stop(&mut child).await;
                    return Err(Error::other("flatpak did not end"));
                }
            };
            if !asked && says_nothing_to_do(&text) {
                // it also ends badly when only its catalogue of apps could not be read
                outcome.understood = !has_foreign_words(&text) || status.success();
            }
            outcome.finished = agreed && status.success();
            // a process it left behind may hold the pipe open: what has come until then is all it said
            if timeout(END, &mut drained).await.is_err() {
                drained.abort();
            }
            outcome.errors = String::from_utf8_lossy(&errors.take()).into_owned();
            if garbled {
                outcome.errors.insert_str(0, &format!("{GARBLED}\n"));
            }
            Ok(outcome)
        }
    }

    /// Both ends of a raw pseudo terminal: ours to read, ours to write, and the program's.
    fn terminal() -> Result<(Receiver, File, OwnedFd), Error> {
        let size = Winsize {
            ws_row: 50,
            ws_col: COLUMNS,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let system = |e: nix::Error| Error::os(Some(e as i32), "terminal");
        let OpenptyResult { master, slave } = openpty(Some(&size), None).map_err(system)?;
        let mut mode = tcgetattr(&slave).map_err(system)?;
        cfmakeraw(&mut mode); // no echo of our answers, no \r
        tcsetattr(&slave, SetArg::TCSANOW, &mode).map_err(system)?;
        for fd in [&master, &slave] {
            fcntl(fd, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC)).map_err(system)?;
        }
        let answers = File::from(master.try_clone()?); // close-on-exec too
        // a terminal reads like a pipe, and tokio has no type of its own for it
        Ok((Receiver::from_owned_fd_unchecked(master)?, answers, slave))
    }

    /// The next bytes the program printed; 0 once it is gone (Linux says EIO then).
    async fn read(terminal: &mut Receiver, buffer: &mut [u8]) -> Result<usize, Error> {
        match terminal.read(buffer).await {
            Err(e) if e.raw_os_error() == Some(nix::libc::EIO) => Ok(0),
            read => Ok(read?),
        }
    }

    /// The text at the start of `bytes`; an unfinished last character stays there.
    fn take_text(bytes: &mut Vec<u8>) -> String {
        let whole = match std::str::from_utf8(bytes) {
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            _ => bytes.len(),
        };
        let rest = bytes.split_off(whole);
        let text = String::from_utf8_lossy(bytes).into_owned();
        *bytes = rest;
        text
    }

    /// Everything a pipe gives, but at most `MOST` of it kept: a full pipe would stop the program.
    async fn drain(pipe: Option<impl AsyncRead + Unpin>, kept: &RefCell<Vec<u8>>) {
        let Some(mut pipe) = pipe else { return };
        let mut buffer = [0; 16 * 1024];
        while let Ok(read @ 1..) = pipe.read(&mut buffer).await {
            let mut kept = kept.borrow_mut();
            let room = MOST - kept.len();
            kept.extend_from_slice(&buffer[..read.min(room)]);
        }
    }

    /// SIGTERM first, so that `flatpak` removes its unfinished download.
    async fn stop(child: &mut Child) {
        if let Some(pid) = child.id() {
            let _ = kill(Pid::from_raw(pid.cast_signed()), Signal::SIGTERM);
        }
        if timeout(END, child.wait()).await.is_err() {
            let _ = child.kill().await;
        }
    }

    fn started(error: std::io::Error) -> Error {
        match error.kind() {
            std::io::ErrorKind::NotFound => Error::new(NO_FLATPAK, "flatpak is not installed"),
            _ => error.into(),
        }
    }

    impl Console for System {
        fn now(&self) -> i64 {
            dk::time::now_secs()
        }

        async fn game(&self) -> bool {
            let proc = self.proc.clone();
            // unknown counts as a game: nothing starts then
            dk::blocking(move || Ok(game_in(&proc)))
                .await
                .unwrap_or(true)
        }

        fn online(&self) -> bool {
            online_in(&self.proc)
        }

        fn exists(&self, scope: Scope) -> bool {
            let dir = match scope {
                Scope::System => self.system_dir.clone(),
                Scope::User => self.user_dir(),
            };
            dir.join("repo").is_dir()
        }

        fn has_flatpak(&self) -> bool {
            self.program.is_file()
        }

        async fn list(&self, scope: Scope) -> Result<Vec<Installed>, Error> {
            let place = format!("--{}", scope.as_str());
            let columns = "--columns=ref,name,version,active,origin,options,size";
            parse_list(
                &self
                    .read(scope, &["list", &place, "--all", "--json", columns])
                    .await?,
            )
        }

        async fn sources(&self, scope: Scope) -> Result<BTreeSet<String>, Error> {
            let args = [
                "remotes",
                &format!("--{}", scope.as_str()),
                "--show-disabled",
                "--columns=name,url,options",
                "--json",
            ];
            parse_sources(&self.read(scope, &args).await?)
        }

        async fn offers(&self, scope: Scope, remote: &str) -> Result<Vec<Offer>, Error> {
            let place = format!("--{}", scope.as_str());
            let (refreshed, limit) = self.refresh(scope, remote).await;
            let columns = "--columns=ref,version,commit";
            let args = [
                "remote-ls",
                &place,
                "--updates",
                "--all",
                "--json",
                columns,
                "--",
                remote,
            ];
            let mut offers = parse_offers(&self.read_within(limit, scope, &args).await?)?;
            if !refreshed {
                offers.iter_mut().for_each(|offer| offer.version.clear());
            }
            Ok(offers)
        }

        async fn catalog(&self, scope: Scope, remote: &str) -> Result<Vec<Listed>, Error> {
            // an old copy is better than none
            let (_, limit) = self.refresh(scope, remote).await;
            let place = format!("--{}", scope.as_str());
            let columns = "--columns=ref,origin,name,description,version,download-size";
            let args = [
                "remote-ls",
                &place,
                "--app",
                "--json",
                columns,
                "--",
                remote,
            ];
            parse_catalog(&self.read_within(limit, scope, &args).await?)
        }

        async fn has_masks(&self, scope: Scope) -> Result<bool, Error> {
            let place = format!("--{}", scope.as_str());
            let output = self.read(scope, &["mask", &place]).await?;
            Ok(parse_masks(&String::from_utf8_lossy(&output)))
        }

        async fn running(&self) -> Result<BTreeSet<String>, Error> {
            // the user's own: they run in this user's session, whichever installation they come from
            let output = self
                .read(Scope::User, &["ps", "--columns=application"])
                .await?;
            Ok(parse_running(&String::from_utf8_lossy(&output))
                .into_iter()
                .collect())
        }

        async fn update(
            &self,
            scope: Scope,
            refs: &[String],
            watcher: &mut dyn Watcher,
        ) -> Result<Outcome, Error> {
            let mut args = vec![
                "update".to_owned(),
                format!("--{}", scope.as_str()),
                "--".into(),
            ];
            args.extend_from_slice(refs);
            self.transaction(scope, &args, watcher).await
        }

        async fn install(
            &self,
            scope: Scope,
            source: &str,
            full_ref: &str,
            watcher: &mut dyn Watcher,
        ) -> Result<Outcome, Error> {
            let place = format!("--{}", scope.as_str());
            let args = ["install", &place, "--", source, full_ref];
            self.transaction(scope, &args.map(str::to_owned), watcher)
                .await
        }

        async fn uninstall(
            &self,
            scope: Scope,
            full_ref: &str,
            watcher: &mut dyn Watcher,
        ) -> Result<Outcome, Error> {
            let place = format!("--{}", scope.as_str());
            let args = ["uninstall", &place, "--", full_ref];
            self.transaction(scope, &args.map(str::to_owned), watcher)
                .await
        }

        async fn remove_unused(
            &self,
            scope: Scope,
            watcher: &mut dyn Watcher,
        ) -> Result<Outcome, Error> {
            let args = ["uninstall", &format!("--{}", scope.as_str()), "--unused"];
            self.transaction(scope, &args.map(str::to_owned), watcher)
                .await
        }
    }
}

/// Plugins run on Linux only; elsewhere this only builds, so that everything else can be tested there.
#[cfg(not(unix))]
impl Console for System {
    fn now(&self) -> i64 {
        dk::time::now_secs()
    }
    async fn game(&self) -> bool {
        game_in(&self.proc)
    }
    fn online(&self) -> bool {
        online_in(&self.proc)
    }
    fn exists(&self, _scope: Scope) -> bool {
        false
    }
    fn has_flatpak(&self) -> bool {
        false
    }
    async fn list(&self, _scope: Scope) -> Result<Vec<Installed>, Error> {
        Err(self.elsewhere())
    }
    async fn sources(&self, _scope: Scope) -> Result<BTreeSet<String>, Error> {
        Err(self.elsewhere())
    }
    async fn offers(&self, _scope: Scope, _remote: &str) -> Result<Vec<Offer>, Error> {
        Err(self.elsewhere())
    }
    async fn catalog(&self, _scope: Scope, _remote: &str) -> Result<Vec<Listed>, Error> {
        Err(self.elsewhere())
    }
    async fn has_masks(&self, _scope: Scope) -> Result<bool, Error> {
        Err(self.elsewhere())
    }
    async fn running(&self) -> Result<BTreeSet<String>, Error> {
        Err(self.elsewhere())
    }
    async fn update(
        &self,
        _scope: Scope,
        _refs: &[String],
        _watcher: &mut dyn Watcher,
    ) -> Result<Outcome, Error> {
        Err(self.elsewhere())
    }
    async fn install(
        &self,
        _scope: Scope,
        _source: &str,
        _full_ref: &str,
        _watcher: &mut dyn Watcher,
    ) -> Result<Outcome, Error> {
        Err(self.elsewhere())
    }
    async fn uninstall(
        &self,
        _scope: Scope,
        _full_ref: &str,
        _watcher: &mut dyn Watcher,
    ) -> Result<Outcome, Error> {
        Err(self.elsewhere())
    }
    async fn remove_unused(
        &self,
        _scope: Scope,
        _watcher: &mut dyn Watcher,
    ) -> Result<Outcome, Error> {
        Err(self.elsewhere())
    }
}

#[cfg(not(unix))]
impl System {
    fn elsewhere(&self) -> Error {
        Error::new(NO_FLATPAK, "Flatpak runs on Linux only")
    }
}

#[cfg(test)]
#[path = "console_tests.rs"]
mod tests;
