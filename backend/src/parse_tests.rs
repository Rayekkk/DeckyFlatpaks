// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! Outputs recorded from Flatpak 1.18.4 on SteamOS 3.9.10.

use proptest::prelude::*;

use super::*;

const PLAN: &str = "Looking for updates…
Required runtime for io.dfp.Two/x86_64/stable (runtime/io.dfp.Platform/x86_64/2) found in remote lab
Do you want to install it? [Y/n]: 

New io.dfp.One permissions:
    ipc,network\tfile access [1]\tdbus access [2]

    [1] home, xdg-download
    [2] org.freedesktop.Notifications


 1.\t   \tio.dfp.One.Locale\tstable\tu\tlab\t< 307.5\u{a0}kB (partial)
 2.\t   \tio.dfp.Platform\t1\tu\tlab\t< 7.5\u{a0}MB
 3.\t   \tio.dfp.One\tstable\tu\tlab\t< 2.1\u{a0}MB
 4.\t   \tio.dfp.Platform\t2\ti\tlab\t< 2.2\u{a0}MB
 5.\t   \torg.freedesktop.Platform\t21.08\tr

Proceed with these changes to the user installation? [Y/n]: ";

#[test]
fn a_plan_has_its_steps_permissions_and_new_runtimes() {
    let plan = parse_plan(PLAN);
    let steps: Vec<_> = plan
        .steps
        .iter()
        .map(|s| (s.op, s.id.as_str(), s.branch.as_str(), s.size))
        .collect();
    assert_eq!(
        steps,
        [
            (Op::Update, "io.dfp.One.Locale", "stable", 307_500),
            (Op::Update, "io.dfp.Platform", "1", 7_500_000),
            (Op::Update, "io.dfp.One", "stable", 2_100_000),
            (Op::Install, "io.dfp.Platform", "2", 2_200_000),
            (Op::Remove, "org.freedesktop.Platform", "21.08", 0),
        ]
    );
    assert_eq!(
        plan.permissions["io.dfp.One"],
        [
            "ipc",
            "network",
            "file access: home, xdg-download",
            "dbus access: org.freedesktop.Notifications"
        ]
    );
    assert_eq!(
        plan.needs,
        [("io.dfp.Two".to_owned(), "io.dfp.Platform".to_owned())]
    );
    assert!(plan.replaced.is_empty());
}

/// The app names its permissions itself, and Flatpak prints the names as they are.
#[test]
fn permissions_cannot_be_hidden_by_their_names() {
    let plan = |names: &str| {
        parse_plan(&format!(
            "New io.x.Evil permissions:\n    {names}\tfile access [1]\n\n    [1] home\n\n\n 1.\t   \tio.x.Evil\tstable\tu\tlab\t< 1.0\u{a0}MB\n\nProceed with these changes to the user installation? [Y/n]: "
        ))
    };
    let honest = plan("network");
    assert!(!honest.garbled);
    assert_eq!(
        honest.permissions["io.x.Evil"],
        ["network", "file access: home"]
    );
    for names in [
        "\nTools\tnetwork",
        "\nNew ../x permissions:\nnetwork",
        "a\n    [1] nothing\tnetwork",
        "a\n    [9] x\tnetwork",
        "a\n    [9] x\nnetwork",
        "a [9]\n    [9] x\tnetwork",
        "network [1]",
        "\n\n\nInfo: app io.x.A branch b\tnetwork",
    ] {
        let wanted = &plan(names).permissions["io.x.Evil"];
        assert!(
            wanted.iter().any(|w| w == UNREADABLE),
            "{names:?}: {wanted:?}"
        );
        assert!(wanted.iter().any(|w| w.contains("network")), "{names:?}");
    }
    // nor behind a long list
    let long = "x".repeat(400);
    let wanted = &plan(&format!("{long},network")).permissions["io.x.Evil"];
    assert_eq!(wanted[0].len(), 400);
    let long = parse_plan(&format!(
        "New io.x.A permissions:\n    dbus access [1]\n\n    [1] {long}, network\n"
    ));
    assert!(
        long.permissions["io.x.A"][0].ends_with("network") && long.permissions["io.x.A"].len() == 1
    );
    // another app's title takes the rest, which still has to be agreed to
    let other = plan("\nNew io.x.Good permissions:\n    network").permissions;
    assert_eq!(other["io.x.Evil"], [UNREADABLE]);
    assert_eq!(other["io.x.Good"].len(), 2);
    // a row of its own
    for names in [
        "\n 1.\t \tio.x.A\tstable\tr",
        "\n 1.\t \tio.x.A\tstable\tu\tlab\t1 MB",
    ] {
        assert!(plan(names).garbled, "{names:?}");
    }
    assert!(parse_plan(" 1.\t \tio.x.A\tstable\tr\n 3.\t \tio.x.B\tstable\tr").garbled);
}

#[test]
fn another_architecture_has_a_cell_of_its_own() {
    let step = parse_plan(" 1.\t   \tio.dfp.One\ti386\tstable\tu\tlab\t< 1.0\u{a0}GB").steps;
    assert_eq!(
        step,
        [Step {
            op: Op::Update,
            id: "io.dfp.One".into(),
            arch: Some("i386".into()),
            branch: "stable".into(),
            size: 1_000_000_000,
        }]
    );
}

#[test]
fn a_branch_named_like_an_operation_is_a_branch() {
    for branch in ["i", "u", "r"] {
        for arch in [None, Some("i386")] {
            let cell = arch.map(|arch| format!("{arch}\t")).unwrap_or_default();
            let start = format!(" 1.\t   \tio.x.A\t{cell}{branch}");
            for (end, op, size) in [
                ("r", Op::Remove, 0),
                ("u\tlab\t< 1.0\u{a0}MB", Op::Update, 1_000_000),
                ("i\tr\t< 1.0\u{a0}MB", Op::Install, 1_000_000),
            ] {
                let row = format!("{start}\t{end}");
                let step = Step {
                    op,
                    id: "io.x.A".into(),
                    arch: arch.map(str::to_owned),
                    branch: branch.into(),
                    size,
                };
                assert_eq!(parse_step(&row), Some(step), "{row:?}");
            }
        }
    }
    // an operation with the cells of another one, or cells Flatpak does not print
    for end in [
        "stable\tu",
        "stable\tu\tlab",
        "i386\tstable\tu",
        "stable\tr\tlab\t< 1.0\u{a0}MB",
        "i386\tstable\tr\tlab\t< 1.0\u{a0}MB",
        "i386\tstable\tu\tlab\t< 1.0\u{a0}MB\tx",
        "stable\tr\t",
        "r",
    ] {
        let row = format!(" 1.\t   \tio.x.A\t{end}");
        assert_eq!(parse_step(&row), None, "{row:?}");
    }
}

#[test]
fn a_replaced_app_is_known() {
    let text = "\nInfo: app io.dfp.Three branch stable is end-of-life, in favor of io.dfp.Four branch stable\nReplace? [Y/n]: ";
    assert_eq!(parse_plan(text).replaced["io.dfp.Three"], "io.dfp.Four");
    assert_eq!(parse_prompt(text), Some(Prompt::Answer("n")));
    let runtime = "Info: runtime org.a.B branch 1 is end-of-life, in favor of org.a.C branch 1\n";
    assert!(parse_plan(runtime).replaced.is_empty());
}

#[test]
fn only_a_question_gets_an_answer() {
    assert_eq!(parse_prompt(PLAN), Some(Prompt::Proceed));
    let install = &PLAN[..PLAN.find("[Y/n]: ").unwrap() + 7];
    assert_eq!(parse_prompt(install), Some(Prompt::Answer("y")));
    let which = "   1) lab\n   2) bad\n\nWhich do you want to install (0 to abort)? [0-2]: ";
    assert_eq!(parse_prompt(which), Some(Prompt::Answer("1")));
    // not whole yet, already answered, or no question
    for text in [
        PLAN.trim_end(),
        "Proceed with these changes to the user installation? [Y/n]:",
        &format!("{PLAN}\n"),
        "",
        "    ipc\tfile access [1]",
    ] {
        assert_eq!(parse_prompt(text), None, "{text:?}");
    }
}

#[test]
fn nothing_to_do_is_said_in_three_ways() {
    assert!(says_nothing_to_do(
        "Looking for updates…\n\nNothing to update.\n"
    ));
    assert!(says_nothing_to_do("Nothing to do.\n"));
    assert!(says_nothing_to_do("Nothing unused to uninstall\n"));
    assert!(!says_nothing_to_do(PLAN));
    assert!(!says_nothing_to_do(""));
}

#[test]
fn a_list_keeps_what_it_understands() {
    let list = br#"[
      {"ref": "com.discordapp.Discord/x86_64/stable", "name": "Discord", "version": "1.0.176",
       "active_commit": "a84f064b1806", "origin": "flathub", "options": "current", "installed_size": "598.7 MB"},
      {"ref": "org.freedesktop.Platform.Locale/x86_64/21.08", "name": "", "version": "", "active_commit": "3430c56e952f",
       "origin": "flathub", "options": "runtime,partial (/pl),eol=no longer, current", "installed_size": "13 bytes"},
      {"ref": "io.x.EndOfLife/x86_64/stable", "name": "End\nof life", "options": "current,eol=the runtime,runtime"},
      {"ref": "--system/x86_64/stable"}, {"ref": "a/b"}, {"name": "x"}, 7
    ]"#;
    let list = parse_list(list).unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(
        list[0].full_ref(),
        "app/com.discordapp.Discord/x86_64/stable"
    );
    assert_eq!(
        (list[0].size, list[0].name.as_str()),
        (598_700_000, "Discord")
    );
    assert_eq!(
        list[1].full_ref(),
        "runtime/org.freedesktop.Platform.Locale/x86_64/21.08"
    );
    assert_eq!(
        (list[1].name.as_str(), list[1].size),
        ("org.freedesktop.Platform.Locale", 13)
    );
    assert!(list[2].app && list[2].name == "End of life");
    assert_eq!(parse_list(b"\n"), Ok(vec![]));
    assert!(parse_list(b"error: something").is_err());
    assert!(parse_list(b"{}").is_err());
}

#[test]
fn offers_have_whole_refs() {
    let offers = br#"[{"ref": "app/com.discordapp.Discord/x86_64/stable", "version": "1.0.176", "commit": "f725eb0da2ce"},
        {"ref": "com.x.Y/x86_64/stable", "version": "1"}]"#;
    let offer = Offer {
        full_ref: "app/com.discordapp.Discord/x86_64/stable".into(),
        version: "1.0.176".into(),
        commit: "f725eb0da2ce".into(),
    };
    assert_eq!(parse_offers(offers), Ok(vec![offer]));
}

#[test]
fn progress_lines() {
    let at = |step, of, percent| Some(Progress { step, of, percent });
    for (line, expected) in [
        (
            "Updating 2/5… ███████▌  45%  2.3\u{a0}MB/s  00:12",
            at(2, 5, 45),
        ),
        ("Installing 1/3…", at(1, 3, 0)),
        ("Updating… ████ 100%", at(1, 1, 100)),
        ("Uninstalling 4/5…", at(4, 5, 0)),
        ("Updating 0/5…", None),
        ("Updating 6/5…", None),
        ("Updating appstream data for user remote lab", None),
        ("Updates complete.", None),
    ] {
        assert_eq!(parse_progress(line), expected, "{line}");
    }
}

#[test]
fn a_silent_source_is_not_up_to_date() {
    let errors = "F: Warning: Treating remote fetch error as non-fatal since app/io.dfp.One/x86_64/stable is already installed: No such ref 'app/io.dfp.One/x86_64/stable' in remote bad
F: Warning: Treating remote fetch error as non-fatal since runtime/io.dfp.One.Locale/x86_64/stable is already installed: No such ref
F: Warning: Treating remote fetch error as non-fatal since app/io.dfp.One/x86_64/stable is already installed: again";
    assert_eq!(
        parse_unchecked(errors),
        [
            "app/io.dfp.One/x86_64/stable",
            "runtime/io.dfp.One.Locale/x86_64/stable"
        ]
    );
}

#[test]
fn running_apps_and_masks() {
    assert_eq!(
        parse_running("io.b.B\nio.a.A\nio.b.B\n\n"),
        ["io.a.A", "io.b.B"]
    );
    assert!(parse_masks("  io.x.Y\n"));
    assert!(!parse_masks(""));
    assert!(!parse_masks("No masked patterns\n"));
}

#[test]
fn reasons_are_for_people() {
    for (errors, part) in [
        (
            "Error: Not enough disk space to complete this operation",
            "free space",
        ),
        (
            "error: Unable to load summary from remote flathub: While fetching https://x: [7] Could not connect",
            "internet",
        ),
        (
            "error: GPG verification enabled, but no signatures found",
            "signature",
        ),
        (
            "F: Warning: Treating remote fetch error as non-fatal\nWarning: Failed to do it: odd\nerror: There were",
            "Failed to do it: odd",
        ),
        ("", "gave no reason"),
    ] {
        assert!(
            explain(errors).contains(part),
            "{errors} -> {}",
            explain(errors)
        );
    }
}

#[test]
fn sizes() {
    for (text, size) in [
        ("< 307.5\u{a0}kB (partial)", 307_500),
        ("5.9 MB", 5_900_000),
        ("1.2\u{a0}GB", 1_200_000_000),
        ("13 bytes", 13),
        ("-", 0),
        ("", 0),
        ("1.2.3 MB", 0),
    ] {
        assert_eq!(parse_size(text), size, "{text}");
    }
}

#[test]
fn only_whole_refs_reach_flatpak() {
    assert!(is_full_ref("app/com.x.Y/x86_64/stable"));
    for bad in [
        "com.x.Y/x86_64/stable",
        "app/--user/x86_64/stable",
        "app/../x86_64/stable",
        "app/com.x.Y/x86_64",
        "app/com.x.Y/x86_64/stable/x",
        "app/com x/x86_64/stable",
        "app//x86_64/stable",
    ] {
        assert!(!is_full_ref(bad), "{bad}");
    }
}

proptest! {
    /// Anything a source can send is read without a panic, and nothing unsafe comes out of it.
    #[test]
    fn any_output_is_safe(text in "(?s)([ -~\t\n…█]|New |Info: app |Required runtime for |permissions:\n    |\\[1\\]| 1\\.\t\t){0,60}") {
        let plan = parse_plan(&text);
        prop_assert!(plan.steps.iter().all(|s| plain(&s.id) && plain(&s.branch)));
        prop_assert!(parse_unchecked(&text).iter().all(|r| is_full_ref(r)));
        prop_assert!(parse_running(&text).iter().all(|id| plain(id)));
        for line in text.lines() {
            if let Some(p) = parse_progress(line) {
                prop_assert!(p.step >= 1 && p.step <= p.of && p.percent <= 100);
            }
        }
        parse_prompt(&text);
        parse_size(&text);
        parse_masks(&text);
        explain(&text);
    }

    #[test]
    fn any_bytes_are_a_list_or_an_error(data in proptest::collection::vec(any::<u8>(), 0..200)) {
        let _ = parse_list(&data);
        let _ = parse_offers(&data);
    }

    #[test]
    fn any_entry_is_whole_or_left_out(full_ref in "[-a-z./]{0,20}", other in "(?s).{0,20}") {
        let entry = serde_json::json!([{"ref": full_ref, "name": other, "options": other, "commit": 3}]);
        for i in parse_list(entry.to_string().as_bytes()).unwrap() {
            prop_assert!(is_full_ref(&i.full_ref()));
            prop_assert!(!i.name.contains('\n'));
        }
    }
}
