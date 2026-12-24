// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

use super::*;

/// A folder of its own for each test, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("flatpaks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_game_is_what_steam_started() {
    let proc = Folder::new("game");
    assert!(!game_in(&proc.0));
    proc.write("self/cmdline", "AppId=999\0");
    proc.write("7/cmdline", "reaper\0AppId=0\0AppId=x\0");
    proc.write("7/environ", "SteamAppId=0\0SteamAppId=\0");
    assert!(!game_in(&proc.0));
    proc.write("8/environ", "HOME=/x\0SteamAppId=111\0");
    assert!(game_in(&proc.0));
    proc.write("8/environ", "");
    proc.write("9/cmdline", "reaper\0SteamLaunch\0AppId=222\0--\0");
    assert!(game_in(&proc.0));
}

#[test]
fn a_default_route_is_a_way_out() {
    let proc = Folder::new("online");
    let head = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\n";
    let lan = "wlan0\t0001A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n";
    let own = "00000000000000000000000000000000 00 00000000000000000000000000000000 00 00000000000000000000000000000000 ffffffff 00000001 00000000 00200200       lo\n";
    assert!(!online_in(&proc.0));
    proc.write("net/route", &format!("{head}{lan}"));
    proc.write("net/ipv6_route", own);
    assert!(!online_in(&proc.0));
    // half of all addresses
    let half = "tun0\t00000000\t0101A8C0\t0003\t0\t0\t0\t00000080\t0\t0\t0\n";
    proc.write("net/route", &format!("{head}{half}{lan}"));
    assert!(!online_in(&proc.0));
    proc.write("net/ipv6_route", &own.replace("lo", "wlan0"));
    assert!(online_in(&proc.0));
    proc.write("net/ipv6_route", own);
    let way = "wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n";
    proc.write("net/route", &format!("{head}{way}{lan}"));
    assert!(online_in(&proc.0));
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn block_on<F: Future>(f: F) -> F::Output {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tokio::task::LocalSet::new().block_on(&runtime, f)
    }

    /// Puts `text` in place of `flatpak`. A process that another test starts at that moment may hold the new file open
    /// for writing, and then it does not run yet ("Text file busy").
    fn write_flatpak(folder: &Folder, text: &str) -> PathBuf {
        folder.write("flatpak", text);
        let program = folder.0.join("flatpak");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        while std::process::Command::new(&program)
            .arg("config")
            .output()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::ExecutableFileBusy)
        {}
        program
    }

    /// A console whose `flatpak` is `script`.
    fn console(folder: &Folder, script: &str) -> System {
        let languages =
            r#"[ "$1" = config ] && { echo 'languages: *unset* (default: pl)'; exit; }"#;
        let program = write_flatpak(folder, &format!("#!/bin/sh\n{languages}\n{script}\n"));
        System {
            program,
            system_dir: folder.0.join("system"),
            ..System::new(folder.0.clone())
        }
    }

    struct Say(bool, Vec<Progress>);
    impl Watcher for Say {
        fn agree(&mut self, _plan: &Plan) -> bool {
            self.0
        }
        fn progress(&mut self, progress: Progress) {
            self.1.push(progress);
        }
    }

    const ASKS: &str = r#"
[ -t 0 ] && [ -t 1 ] || exit 9
printf 'Do you want to install it? [Y/n]: '; read a; [ "$a" = y ] || exit 8
printf '\nReplace? [Y/n]: '; read a; [ "$a" = n ] || exit 7
printf ' 1.\t \tio.x.One\tstable\tu\tlab\t< 2 MB\n\nProceed with these changes to the user installation? [Y/n]: '
read a; echo "$a" > answer
[ "$a" = y ] || exit 1
printf 'Updating 1/1\342'; sleep 0.1; printf '\200\246 50%%\nUpdating 1/1… 100%%\n'"#;

    #[test]
    fn flatpak_is_asked_and_answered_on_a_terminal() {
        let folder = Folder::new("asks");
        let script = format!("cd '{}'\n{ASKS}", folder.0.display());
        let console = console(&folder, &script);
        for yes in [true, false] {
            let mut say = Say(yes, vec![]);
            let outcome = block_on(console.update(Scope::User, &[], &mut say)).unwrap();
            assert!(outcome.understood);
            assert_eq!(outcome.finished, yes);
            assert_eq!(outcome.plan.steps.len(), 1);
            let answer = std::fs::read_to_string(folder.0.join("answer")).unwrap();
            assert_eq!(answer.trim(), if yes { "y" } else { "n" });
            let percents: Vec<u8> = say.1.iter().map(|p| p.percent).collect();
            assert_eq!(percents, if yes { vec![50, 100] } else { vec![] });
        }
    }

    #[test]
    fn a_second_plan_is_not_agreed_to() {
        let folder = Folder::new("second");
        let plan = r"printf ' 1.\t \tio.x.One\tstable\tu\tlab\t1 MB\n\nProceed with these changes to the user installation? [Y/n]: '";
        let script = format!(
            "{plan}; read a; {plan}; read b; echo \"$a $b\" > '{}/answers'; [ \"$b\" = y ]",
            folder.0.display()
        );
        let system = console(&folder, &script);
        let outcome = block_on(system.update(Scope::User, &[], &mut Say(true, vec![]))).unwrap();
        assert!(!outcome.finished);
        let answers = std::fs::read_to_string(folder.0.join("answers")).unwrap();
        assert_eq!(answers, "y n\n");
    }

    #[test]
    fn a_long_answer_is_read_whole_but_not_without_end() {
        let folder = Folder::new("long");
        let catalog = |size: u32| {
            let script = format!(
                r#"[ "$1" = update ] && exit
printf '[{{"ref":"app/io.x.One/x86_64/stable","origin":"lab","description":"'
head -c {size} /dev/zero | tr '\0' x; printf '"}}]'"#
            );
            block_on(console(&folder, &script).catalog(Scope::User, "lab"))
        };
        assert_eq!(catalog(2_000_000).unwrap().len(), 1);
        assert!(catalog(17_000_000).is_err());
        // lines of 3 + 3 + 1 bytes: whole characters never add up to exactly the limit
        let system = console(&folder, "yes '……' | head -c 17000000");
        let e = block_on(system.update(Scope::User, &[], &mut Look)).unwrap_err();
        assert!(e.message().contains("too much"));
    }

    #[test]
    fn the_console_says_what_is_there_and_what_runs() {
        let folder = Folder::new("console");
        let script = r#"case "$*" in
'mask --user') echo 'Masked patterns:'; echo '  io.x.*';;
'mask --system') echo 'No masked patterns';;
'ps --columns=application') echo io.x.One; echo io.x.Two; echo io.x.One;;
*) exit 1;;
esac"#;
        let mut system = console(&folder, script);
        system.proc = folder.0.join("proc");
        let clock = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        assert!(system.now() >= clock.as_secs().cast_signed());
        assert!(!block_on(system.game()) && !system.online());
        folder.write("proc/8/cmdline", "reaper\0AppId=222\0");
        folder.write(
            "proc/net/route",
            "wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n",
        );
        assert!(block_on(system.game()) && system.online());
        assert_eq!(block_on(system.has_masks(Scope::User)), Ok(true));
        assert_eq!(block_on(system.has_masks(Scope::System)), Ok(false));
        let running = BTreeSet::from(["io.x.One".to_owned(), "io.x.Two".to_owned()]);
        assert_eq!(block_on(system.running()), Ok(running));
        assert!(system.has_flatpak());
        system.program = folder.0.join("nothing");
        assert!(!system.has_flatpak());
    }

    #[test]
    fn an_answer_that_is_not_understood_is_not_up_to_date() {
        let folder = Folder::new("odd");
        let odd = console(&folder, "echo 'error: something new' >&2; echo hello");
        let outcome = block_on(odd.update(Scope::User, &[], &mut Look)).unwrap();
        assert!(!outcome.understood && !outcome.finished);
        assert!(outcome.errors.contains("something new"));
        // a source's text may have bytes that are no character
        let done = console(&folder, r"printf '\377\nNothing to update.\n'");
        let outcome = block_on(done.update(Scope::User, &[], &mut Look)).unwrap();
        assert!(outcome.understood && outcome.plan.steps.is_empty());
    }

    #[test]
    fn only_silence_ends_a_download() {
        let folder = Folder::new("silence");
        let ask = "printf ' 1.\\t \\tio.x.One\\tstable\\tu\\tlab\\t1 MB\\nProceed with these changes to the user installation? [Y/n]: '; read a";
        let slow =
            format!("{ask}; for i in 1 2 3 4 5 6 7 8; do echo 'Updating 1/1… 1%'; sleep 0.1; done");
        let mut system = console(&folder, &slow);
        system.silence = Duration::from_millis(400);
        let outcome = block_on(system.update(Scope::User, &[], &mut Say(true, vec![]))).unwrap();
        assert!(outcome.finished);
        let mut system = console(
            &folder,
            &format!(
                "{ask}; echo $$ > '{}/pid'; exec sleep 30",
                folder.0.display()
            ),
        );
        system.silence = Duration::from_millis(400);
        let e = block_on(system.update(Scope::User, &[], &mut Say(true, vec![]))).unwrap_err();
        assert!(e.is_refusal() && e.message().contains("no progress"));
        let pid = std::fs::read_to_string(folder.0.join("pid")).unwrap();
        assert!(!PathBuf::from(format!("/proc/{}", pid.trim())).exists());
        let mut system = console(&folder, "exec sleep 30");
        system.patience = Duration::from_millis(200);
        let e = block_on(system.update(Scope::User, &[], &mut Look)).unwrap_err();
        assert!(e.message().contains("did not answer in time"));
    }

    #[test]
    fn a_slow_catalogue_does_not_take_the_answer_back() {
        let folder = Folder::new("catalogue");
        let mut system = console(
            &folder,
            "echo 'Nothing to update.'; echo late >&2; exec sleep 30",
        );
        system.patience = Duration::from_millis(400);
        let outcome = block_on(system.update(Scope::User, &[], &mut Look)).unwrap();
        assert!(outcome.understood && !outcome.finished);
        assert_eq!(outcome.errors, "late\n");
    }

    #[test]
    fn a_process_left_behind_does_not_hold_the_end() {
        let folder = Folder::new("behind");
        let system = console(
            &folder,
            "echo 'Nothing to update.'; echo late >&2; sleep 20 </dev/null >/dev/null &",
        );
        let started = std::time::Instant::now();
        let outcome = block_on(system.update(Scope::User, &[], &mut Look)).unwrap();
        assert!(started.elapsed() < Duration::from_secs(15));
        assert!(outcome.understood);
        assert_eq!(outcome.errors, "late\n");
    }

    #[test]
    fn a_text_that_only_looks_like_a_question_gets_no_answer() {
        let folder = Folder::new("forged");
        let row = r"printf ' 1.\t \tio.x.One\tstable\tu\tlab\t1 MB\n'";
        let ask = "printf 'Proceed with these changes to the user installation? [Y/n]: '";
        // a source's own words, cut off right there, and then the real question
        let script = format!(
            "{ask}; sleep 0.05; echo; {row}; {ask}; read a; echo \"$a\" > '{0}/a'; read b; echo \"$b\" > '{0}/b'",
            folder.0.display()
        );
        let system = console(&folder, &format!("{script} "));
        let look = block_on(async {
            tokio::time::timeout(
                Duration::from_secs(2),
                system.update(Scope::User, &[], &mut Look),
            )
            .await
        });
        assert!(look.is_err()); // it still waits for a second answer
        assert_eq!(std::fs::read_to_string(folder.0.join("a")).unwrap(), "n\n");
        // no table, or an odd one: nothing to agree to
        for odd in ["true", r"printf ' 2.\t \tio.x.One\tstable\tr\n'"] {
            let script = format!(
                "{odd}; {ask}; read a; echo \"$a\" > '{}/a'",
                folder.0.display()
            );
            let system = console(&folder, &script);
            let outcome =
                block_on(system.update(Scope::User, &[], &mut Say(true, vec![]))).unwrap();
            assert!(!outcome.understood && !outcome.finished);
            assert_eq!(std::fs::read_to_string(folder.0.join("a")).unwrap(), "n\n");
        }
    }

    #[test]
    fn a_source_cannot_say_that_there_is_nothing_to_do() {
        let folder = Folder::new("nothing");
        let garbled = r"printf ' 1.\tx\nNothing to update.\n 1.\t \tio.x.One\tstable\tr\nProceed with these changes to the user installation? [Y/n]: '; read a";
        let reason = r"printf 'Info: app io.x.One branch stable is end-of-life, with reason:\n   x\nNothing to update.\n'";
        for (script, understood) in [
            (garbled.to_owned(), false),
            (format!("{reason}; exit 1"), false),
            (reason.to_owned(), true),
            ("echo 'Nothing to update.'; exit 1".to_owned(), true),
        ] {
            let system = console(&folder, &script);
            let outcome = block_on(system.update(Scope::User, &[], &mut Look)).unwrap();
            assert_eq!(outcome.understood, understood, "{script}");
            if script == garbled {
                assert!(crate::parse::explain(&outcome.errors).contains("does not look right"));
            }
        }
    }

    #[test]
    fn the_sources_are_read_with_those_switched_off() {
        let folder = Folder::new("sources");
        for scope in Scope::ALL {
            let script = format!(
                r#"[ "$*" = "remotes --{} --show-disabled --columns=name,url,options --json" ] || exit 1
echo '[{{"name":"lab","url":"https://x.org/","options":""}},{{"name":"off","url":"https://x.org/","options":"disabled"}}]'"#,
                scope.as_str()
            );
            let sources = block_on(console(&folder, &script).sources(scope)).unwrap();
            assert_eq!(sources, BTreeSet::from(["lab".to_owned()]));
        }
        assert!(block_on(console(&folder, "exit 1").sources(Scope::User)).is_err());
    }

    #[test]
    fn versions_come_from_a_fresh_catalogue_or_not_at_all() {
        let folder = Folder::new("fresh");
        let run = |refresh: &str, scope| {
            let script = format!(
                r#"echo "$*" >> '{}/calls'
[ "$1" = update ] && {{ {refresh}; }}
echo '[{{"ref":"app/io.x.One/x86_64/stable","version":"2","commit":"new"}}]'"#,
                folder.0.display()
            );
            let _ = std::fs::remove_file(folder.0.join("calls"));
            let offers = block_on(console(&folder, &script).offers(scope, "lab")).unwrap();
            let calls = std::fs::read_to_string(folder.0.join("calls")).unwrap();
            let offer = (offers[0].version.clone(), offers[0].commit.clone());
            (offer, calls)
        };
        for scope in Scope::ALL {
            let place = scope.as_str();
            let calls = format!(
                "update --{place} --appstream --noninteractive -- lab\nremote-ls --{place} --updates --all --json --columns=ref,version,commit -- lab\n"
            );
            assert_eq!(
                run("exit 0", scope),
                (("2".into(), "new".into()), calls.clone())
            );
            // an old catalogue would name an old version
            assert_eq!(
                run("echo 'error: no' >&2; exit 1", scope),
                ((String::new(), "new".into()), calls)
            );
        }
    }

    #[test]
    fn an_app_is_installed_and_removed_by_its_whole_ref() {
        let folder = Folder::new("install");
        let row = |op| format!(r"printf ' 1.\t \tio.x.One\tstable\t{op}\n\n'");
        let script = |op| {
            format!(
                "echo \"$*\" > '{0}/args'\n{1}\nprintf 'Proceed with these changes to the system installation? [Y/n]: '; read a; echo \"$a\" > '{0}/answer'",
                folder.0.display(),
                row(op)
            )
        };
        let said = |name: &str| std::fs::read_to_string(folder.0.join(name)).unwrap();
        let one = "app/io.x.One/x86_64/stable";
        for scope in Scope::ALL {
            let place = scope.as_str();
            let system = console(&folder, &script(r"i\tlab\t< 2 MB"));
            let mut say = Say(true, vec![]);
            let outcome = block_on(system.install(scope, "lab", one, &mut say)).unwrap();
            assert!(outcome.finished);
            assert_eq!(said("args"), format!("install --{place} -- lab {one}\n"));
            let outcome = block_on(system.install(scope, "lab", one, &mut Look)).unwrap();
            assert!(outcome.understood && !outcome.finished);
            assert_eq!(said("answer"), "n\n");
            let system = console(&folder, &script("r"));
            let outcome = block_on(system.uninstall(scope, one, &mut say)).unwrap();
            assert!(outcome.finished);
            assert_eq!(said("args"), format!("uninstall --{place} -- {one}\n"));
            let outcome = block_on(system.remove_unused(scope, &mut say)).unwrap();
            assert!(outcome.finished);
            assert_eq!(said("args"), format!("uninstall --{place} --unused\n"));
        }
    }

    #[test]
    fn the_catalogue_has_only_apps() {
        let folder = Folder::new("shop");
        // names are only in the local copy of the catalogue; without it the ids are still found
        let script = r#"[ "$*" = "update --user --appstream --noninteractive -- lab" ] && exec touch "$0.fresh"
[ "$*" = "remote-ls --user --app --json --columns=ref,origin,name,description,version,download-size -- lab" ] && [ -e "$0.fresh" ] || exit 1
echo '[{"ref":"app/io.x.One/x86_64/stable","origin":"lab","name":"One","description":"d","version":"1","download_size":"2 kB"}]'"#;
        let apps = block_on(console(&folder, script).catalog(Scope::User, "lab")).unwrap();
        assert_eq!((apps[0].name.as_str(), apps[0].size), ("One", 2000));
        assert!(block_on(console(&folder, "exit 1").catalog(Scope::User, "lab")).is_err());
        // after a silent refresh the wait for the list is a short one
        let script = r#"[ "$1" = update ] && exec sleep 20; sleep 0.7; echo '[]'"#;
        let mut silent = console(&folder, script);
        silent.reading = Duration::from_millis(300);
        let e = block_on(silent.catalog(Scope::User, "lab")).unwrap_err();
        assert!(crate::parse::explain(e.message()).contains("internet connection"));
    }

    #[test]
    fn a_source_too_slow_for_its_catalogue_still_says_what_it_has() {
        let folder = Folder::new("slow");
        let script = r#"[ "$1" = update ] && exec sleep 20
echo '[{"ref":"app/io.x.One/x86_64/stable","origin":"lab","version":"2","commit":"new"}]'"#;
        let mut slow = console(&folder, script);
        slow.reading = Duration::from_secs(2);
        let offers = block_on(slow.offers(Scope::User, "lab")).unwrap();
        assert_eq!(
            (offers[0].commit.as_str(), offers[0].version.as_str()),
            ("new", "")
        );
        assert_eq!(block_on(slow.catalog(Scope::User, "lab")).unwrap().len(), 1);
        // one that fails at once is not slow: its list gets the whole time
        let script = r#"[ "$1" = update ] && exit 1; sleep 0.4; echo '[]'"#;
        let mut failing = console(&folder, script);
        failing.reading = Duration::from_millis(1200);
        assert_eq!(block_on(failing.catalog(Scope::User, "lab")), Ok(vec![]));
    }

    #[test]
    fn a_language_is_named_only_when_flatpak_knows_none() {
        let folder = Folder::new("language");
        let mut system = console(&folder, "");
        system.locale = folder.0.join("locale.conf");
        let update = |default: &str| {
            let script = format!(
                "#!/bin/sh\n[ \"$1\" = config ] && {{ echo 'languages: *unset* (default: {default})'; exit; }}\nenv > '{}/env'; echo 'Nothing to update.'",
                folder.0.display()
            );
            write_flatpak(&folder, &script);
            block_on(system.update(Scope::User, &[], &mut Look)).unwrap();
            std::fs::read_to_string(folder.0.join("env")).unwrap()
        };
        let env = update("pl");
        assert!(env.contains("LC_ALL=C.UTF-8") && !env.contains("LANG="));
        assert!(update("*all*").contains("LANG=en_US.UTF-8"));
        folder.write("locale.conf", "LC_TIME=x\nLANG=\"de_DE.UTF-8\"\n");
        let env = update("*all*");
        assert!(env.contains("LANG=de_DE.UTF-8") && env.contains("LC_MESSAGES=C.UTF-8"));
        assert!(!env.contains("LC_ALL"));
    }

    #[test]
    fn a_missing_flatpak_has_its_own_name() {
        let folder = Folder::new("missing");
        let mut system = console(&folder, "");
        system.program = folder.0.join("nothing");
        let e = block_on(system.list(Scope::User)).unwrap_err();
        assert_eq!(e.name(), NO_FLATPAK);
        let e = block_on(system.update(Scope::User, &[], &mut Look)).unwrap_err();
        assert_eq!(e.name(), NO_FLATPAK);
    }

    #[test]
    fn the_environment_is_clean_and_the_refs_are_arguments() {
        let folder = Folder::new("env");
        let script = format!(
            "env > '{0}/env'; printf '%s\\n' \"$@\" > '{0}/args'; echo '[]'",
            folder.0.display()
        );
        let system = console(&folder, &script);
        assert_eq!(block_on(system.offers(Scope::System, "-x")), Ok(vec![]));
        let env = std::fs::read_to_string(folder.0.join("env")).unwrap();
        assert!(
            env.contains("LC_ALL=C.UTF-8")
                && !env.contains("CARGO")
                && !env.contains("FLATPAK_USER_DIR")
        );
        let args = std::fs::read_to_string(folder.0.join("args")).unwrap();
        assert!(args.ends_with("--\n-x\n"));
        // whose apps use the system's runtimes
        folder.write(".local/share/flatpak/repo/config", "");
        block_on(system.list(Scope::System)).unwrap();
        let env = std::fs::read_to_string(folder.0.join("env")).unwrap();
        assert!(env.contains(&format!(
            "FLATPAK_USER_DIR={}/.local/share/flatpak",
            folder.0.display()
        )));
    }

    /// Run by check-rust.sh as root.
    #[test]
    #[ignore = "needs root"]
    fn owners_of_the_users_installation_stay_the_user() {
        use std::os::unix::fs::{MetadataExt, chown};
        let uid: u32 = std::env::var("UNPRIVILEGED_UID").unwrap().parse().unwrap();
        let folder = Folder::new("owner");
        let script = format!(
            "id -u > '{0}/uid'; id -G > '{0}/groups'; echo '[]'",
            folder.0.display()
        );
        let system = console(&folder, &script);
        chown(&folder.0, Some(uid), Some(uid)).unwrap();
        block_on(system.list(Scope::User)).unwrap();
        assert_eq!(std::fs::metadata(folder.0.join("uid")).unwrap().uid(), uid);
        let groups = std::fs::read_to_string(folder.0.join("groups")).unwrap();
        assert_eq!(groups.trim(), uid.to_string());
        for file in ["uid", "groups"] {
            std::fs::remove_file(folder.0.join(file)).unwrap();
        }
        block_on(system.list(Scope::System)).unwrap();
        assert_eq!(
            std::fs::read_to_string(folder.0.join("uid"))
                .unwrap()
                .trim(),
            "0"
        );
    }
}
