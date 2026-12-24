// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! What Flatpak prints, as types. Names, versions and reasons come from the network: one bad entry is left out, never the
//! whole list. Read from Flatpak 1.18.4 in English and with `FLATPAK_FANCY_OUTPUT=0`.

use std::collections::{BTreeMap, BTreeSet};

use dk::{Error, Value};

/// One installed app or runtime.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Installed {
    pub app: bool,
    pub id: String,
    pub arch: String,
    pub branch: String,
    pub name: String,
    pub version: String,
    pub commit: String,
    pub origin: String,
    pub size: u64,
}

impl Installed {
    /// The whole ref, as Flatpak takes it: never read as an option and never matching anything else.
    pub fn full_ref(&self) -> String {
        let kind = if self.app { "app" } else { "runtime" };
        format!("{kind}/{}/{}/{}", self.id, self.arch, self.branch)
    }
}

/// What a source offers for one ref.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    pub full_ref: String,
    pub version: String,
    pub commit: String,
}

/// An app a source has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed {
    pub full_ref: String,
    pub source: String,
    pub name: String,
    pub description: String,
    pub version: String,
    /// Of the app alone, without a runtime it may need.
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Install,
    Update,
    Remove,
}

/// One row of the table Flatpak shows before it asks whether to go on.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub op: Op,
    pub id: String,
    /// Shown only when it is not the console's own.
    pub arch: Option<String>,
    pub branch: String,
    pub size: u64,
}

/// Everything Flatpak says it is about to do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// App id: what it asks for that the installed version did not have; of a new app everything.
    pub permissions: BTreeMap<String, Vec<String>>,
    /// (App id, id of a runtime it needs and that is not installed yet).
    pub needs: Vec<(String, String)>,
    /// App id: the id of the app that replaces it.
    pub replaced: BTreeMap<String, String>,
    /// The table of steps is not one that Flatpak prints by itself, so nobody may agree to it.
    pub garbled: bool,
}

/// The error of a table like that.
pub const GARBLED: &str = "garbled plan";

/// Stands for new permissions that are there but cannot be read, so that they are never agreed to unseen.
pub const UNREADABLE: &str = "permissions that could not be read";

/// How far a running transaction is: the step's number, how many there are, and its percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub step: usize,
    pub of: usize,
    pub percent: u8,
}

/// An id, arch or branch as Flatpak allows it, so also never an option or a path.
fn plain(text: &str) -> bool {
    text.len() <= 255
        && text
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
}

/// `id/arch/branch`, with or without the kind before it.
fn parse_ref(text: &str) -> Option<(Option<bool>, String, String, String)> {
    let parts: Vec<&str> = text.split('/').collect();
    let (kind, rest) = match parts.as_slice() {
        ["app", rest @ ..] if rest.len() == 3 => (Some(true), rest),
        ["runtime", rest @ ..] if rest.len() == 3 => (Some(false), rest),
        rest if rest.len() == 3 => (None, rest),
        _ => return None,
    };
    rest.iter().all(|part| plain(part)).then(|| {
        (
            kind,
            rest[0].to_owned(),
            rest[1].to_owned(),
            rest[2].to_owned(),
        )
    })
}

/// Whether `text` is a whole ref that may be given to Flatpak.
pub fn is_full_ref(text: &str) -> bool {
    parse_ref(text).is_some_and(|(kind, ..)| kind.is_some())
}

/// `253.1 MB` (with a no-break space) in bytes; 0 when it says nothing.
pub fn parse_size(text: &str) -> u64 {
    let start = text
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(text.len());
    let text = &text[start..];
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let number: f64 = text[..end].parse().unwrap_or(0.0);
    let unit = text[end..].trim_start();
    let scale = [("kB", 1e3), ("MB", 1e6), ("GB", 1e9), ("TB", 1e12)]
        .into_iter()
        .find(|(name, _)| unit.starts_with(name))
        .map_or(1.0, |(_, scale)| scale);
    (number * scale).round() as u64 // a number too large for u64 stays its maximum
}

/// The entries of a `--json` answer. No entries is an empty output in some versions.
fn parse_entries(output: &[u8]) -> Result<Vec<Value>, Error> {
    if output.trim_ascii().is_empty() {
        return Ok(vec![]);
    }
    match serde_json::from_slice(output) {
        Ok(Value::Array(entries)) => Ok(entries),
        _ => Err(Error::other("Flatpak's list is not a JSON list")),
    }
}

/// One line of text for the panel, without control characters and not too long.
pub fn clean(text: &str) -> String {
    let short: String = text.chars().take(300).collect();
    one_line(&short)
}

/// The same with everything in it: what an app asks for is never cut.
fn one_line(text: &str) -> String {
    let control = |c: char| if c.is_control() { ' ' } else { c };
    let text: String = text.chars().map(control).collect();
    text.trim().to_owned()
}

fn text(entry: &Value, key: &str) -> String {
    clean(entry[key].as_str().unwrap_or_default())
}

/// `list --all --json`.
pub fn parse_list(output: &[u8]) -> Result<Vec<Installed>, Error> {
    let entry = |entry: Value| {
        let (_, id, arch, branch) = parse_ref(entry["ref"].as_str()?)?;
        let options = entry["options"].as_str().unwrap_or_default();
        // "runtime,partial (/pl),eol=<any text>"
        let options = options.split("eol=").next().unwrap_or_default();
        let name = text(&entry, "name");
        Some(Installed {
            app: !options.split(',').any(|option| option.trim() == "runtime"),
            name: if name.is_empty() { id.clone() } else { name },
            version: text(&entry, "version"),
            commit: text(&entry, "active_commit"),
            origin: text(&entry, "origin"),
            size: parse_size(&text(&entry, "installed_size")),
            id,
            arch,
            branch,
        })
    };
    Ok(parse_entries(output)?
        .into_iter()
        .filter_map(entry)
        .collect())
}

/// `remotes --show-disabled --json`: the names of the sources that can be asked. Flatpak passes over what comes from any
/// other without a word, so an entry that is not understood is an error here.
pub fn parse_sources(output: &[u8]) -> Result<BTreeSet<String>, Error> {
    let odd = || Error::other("Flatpak's list of sources is not understood");
    if output.trim_ascii().is_empty() {
        return Err(odd());
    }
    let mut working = BTreeSet::new();
    for entry in parse_entries(output)? {
        let fields = ["name", "url", "options"].map(|key| entry[key].as_str());
        let [Some(_), Some(url), Some(options)] = fields else {
            return Err(odd());
        };
        let disabled = options.split(',').any(|option| option.trim() == "disabled");
        if !disabled && !["", "-"].contains(&url.trim()) {
            working.insert(text(&entry, "name"));
        }
    }
    Ok(working)
}

/// A source's name that Flatpak cannot take for a file, an address or an option.
pub fn is_source(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('-') && !name.contains(['/', ':'])
}

/// `remote-ls --app --json`.
pub fn parse_catalog(output: &[u8]) -> Result<Vec<Listed>, Error> {
    let entry = |entry: Value| {
        let full_ref = entry["ref"].as_str()?;
        let (Some(true), id, ..) = parse_ref(full_ref)? else {
            return None;
        };
        let (name, source) = (text(&entry, "name"), text(&entry, "origin"));
        is_source(&source).then(|| Listed {
            full_ref: full_ref.to_owned(),
            source,
            name: if name.is_empty() { id } else { name },
            description: text(&entry, "description"),
            version: text(&entry, "version"),
            size: parse_size(&text(&entry, "download_size")),
        })
    };
    Ok(parse_entries(output)?
        .into_iter()
        .filter_map(entry)
        .collect())
}

/// `remote-ls --updates --all --json`.
pub fn parse_offers(output: &[u8]) -> Result<Vec<Offer>, Error> {
    let entry = |entry: Value| {
        let full_ref = entry["ref"].as_str().filter(|text| is_full_ref(text))?;
        Some(Offer {
            full_ref: full_ref.to_owned(),
            version: text(&entry, "version"),
            commit: text(&entry, "commit"),
        })
    };
    Ok(parse_entries(output)?
        .into_iter()
        .filter_map(entry)
        .collect())
}

/// What to type at the end of `text` when Flatpak waits for an answer there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    /// "Proceed with these changes?": the caller decides.
    Proceed,
    Answer(&'static str),
}

pub fn parse_prompt(text: &str) -> Option<Prompt> {
    let line = text.rsplit('\n').next().unwrap_or_default();
    if !line.ends_with("]: ") {
        return None;
    }
    let proceed = line.starts_with("Proceed with these changes to the ");
    Some(if proceed && line.ends_with("? [Y/n]: ") {
        Prompt::Proceed
    } else if line.starts_with("Do you want to install it?") {
        Prompt::Answer("y") // a runtime the new version needs: only makes the plan whole, nothing starts yet
    } else if line.starts_with("Which do you want to install") {
        Prompt::Answer("1") // the first source, as Flatpak itself chooses when nobody is asked
    } else {
        Prompt::Answer("n") // also "Replace?": an app is never swapped for another one here
    })
}

/// Whether the text has words of a source in it, which may imitate Flatpak's own.
pub fn has_foreign_words(text: &str) -> bool {
    text.contains(" is end-of-life, with reason:")
}

/// Flatpak looked and found nothing to do.
pub fn says_nothing_to_do(text: &str) -> bool {
    text.lines().any(|line| {
        ["Nothing to update", "Nothing to do", "Nothing unused"]
            .iter()
            .any(|start| line.starts_with(start))
    })
}

/// The text Flatpak prints up to "Proceed with these changes?".
///
/// Names of permissions come from the app and Flatpak prints them as they are, also with line breaks. So whatever does not
/// fit between the title of the permissions and the table counts as a permission, and a table with odd rows is no table.
pub fn parse_plan(text: &str) -> Plan {
    let mut plan = Plan::default();
    let mut asking: Option<(&str, Vec<&str>)> = None; // whose permissions the lines are about
    let mut in_table = false;
    for line in text.lines() {
        if in_table || row_number(line).is_some() {
            in_table = true;
            match parse_step(line) {
                Some(step) if row_number(line) == Some(plan.steps.len() + 1) => {
                    plan.steps.push(step);
                }
                _ if line.trim().is_empty() || line.starts_with("Proceed with these changes") => {}
                _ => plan.garbled = true,
            }
        } else if let Some(id) = line
            .strip_suffix(" permissions:")
            .map(|id| id.strip_prefix("New ").unwrap_or(id)) // without it: all of an app that is installed now
            .filter(|id| plain(id))
        {
            if let Some((id, block)) = asking.replace((id, vec![])) {
                ask(&mut plan, id, &block);
            }
        } else if let Some((_, block)) = &mut asking {
            block.push(line);
        } else if let Some(rest) = line.strip_prefix("Required runtime for ") {
            if let Some((app, rest)) = rest.split_once(" (")
                && let Some((_, app, ..)) = parse_ref(app)
                && let Some((runtime, _)) = rest.split_once(')')
                && let Some((_, runtime, ..)) = parse_ref(runtime)
            {
                plan.needs.push((app, runtime));
            }
        } else if let Some(rest) = line.strip_prefix("Info: app ")
            && let Some((id, rest)) = rest.split_once(" branch ")
            && let Some((_, new)) = rest.split_once(" is end-of-life, in favor of ")
            && let Some((new, _)) = new.split_once(" branch ")
            && plain(id)
            && plain(new)
        {
            plan.replaced.insert(id.to_owned(), new.to_owned());
        }
    }
    if let Some((id, block)) = asking {
        ask(&mut plan, id, &block);
    }
    plan
}

fn ask(plan: &mut Plan, id: &str, block: &[&str]) {
    let wanted = plan.permissions.entry(id.to_owned()).or_default();
    wanted.extend(parse_permissions(block));
}

/// The number at the start of a row of the table.
fn row_number(line: &str) -> Option<usize> {
    let number = line.split_once('\t')?.0.trim().strip_suffix('.')?;
    let digits = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| number.parse().unwrap_or(usize::MAX))
}

/// ` 1.\t   \t<id>\t[<arch>\t]<branch>\t<op>\t<source>\t< 307.5 kB (partial)`; a removal ends after its op.
///
/// The number of cells tells where the op is: a branch may be called `u` as well.
fn parse_step(line: &str) -> Option<Step> {
    let cells: Vec<&str> = line.split('\t').map(str::trim).collect();
    let (id, arch, branch, op, size) = match cells[..] {
        [_, _, id, branch, op @ "r"] => (id, None, branch, op, ""),
        [_, _, id, arch, branch, op @ "r"] => (id, Some(arch), branch, op, ""),
        [_, _, id, branch, op @ ("i" | "u"), _, size] => (id, None, branch, op, size),
        [_, _, id, arch, branch, op @ ("i" | "u"), _, size] => (id, Some(arch), branch, op, size),
        _ => return None,
    };
    (plain(id) && plain(branch)).then(|| Step {
        op: match op {
            "i" => Op::Install,
            "u" => Op::Update,
            _ => Op::Remove,
        },
        id: id.to_owned(),
        arch: arch.map(str::to_owned),
        branch: branch.to_owned(),
        size: parse_size(size),
    })
}

/// `ipc,network\tfile access [1]` and `[1] home, xdg-download` below: `["ipc", "network", "file access: home, xdg-download"]`.
///
/// Flatpak escapes what is in the lines below, but not the names above them. So every mark has its one line and every line
/// its one mark, or a name was made to look like a line.
fn parse_permissions(block: &[&str]) -> Vec<String> {
    let note = |line: &str| -> Option<(String, String)> {
        let (number, what) = line.trim().strip_prefix('[')?.split_once(']')?;
        number.parse::<u32>().ok()?;
        Some((format!("[{number}]"), one_line(what)))
    };
    let notes: Vec<(String, String)> = block.iter().filter_map(|line| note(line)).collect();
    let mut used = vec![0; notes.len()];
    let mut odd = block.iter().any(|line| {
        !line.trim().is_empty() && !line.starts_with("    ")
            || note(line).is_some() && line.contains('\t')
    });
    let mut wanted = vec![];
    for line in block.iter().filter(|line| note(line).is_none()) {
        for cell in line
            .split(['\t', ','])
            .map(one_line)
            .filter(|c| !c.is_empty())
        {
            let noted = notes
                .iter()
                .position(|(mark, _)| cell.ends_with(mark.as_str()));
            wanted.push(match noted {
                Some(at) => {
                    used[at] += 1;
                    let (mark, what) = &notes[at];
                    format!("{}: {what}", cell[..cell.len() - mark.len()].trim_end())
                }
                None => {
                    odd |= cell.ends_with(']');
                    cell
                }
            });
        }
    }
    if odd || wanted.is_empty() || used.iter().any(|times| *times != 1) {
        wanted.extend(notes.into_iter().map(|(_, what)| what));
        wanted.push(UNREADABLE.into());
    }
    wanted
}

/// `Updating 2/5… ███ 45%  2.3 MB/s  00:12`; a single step has no numbers.
pub fn parse_progress(line: &str) -> Option<Progress> {
    let rest = ["Updating", "Installing", "Uninstalling"]
        .iter()
        .find_map(|verb| line.trim_start().strip_prefix(verb))?;
    let (numbers, rest) = rest.split_once('…')?;
    let (step, of) = match numbers.trim() {
        "" => (1, 1),
        numbers => {
            let (step, of) = numbers.split_once('/')?;
            (step.parse().ok()?, of.parse().ok()?)
        }
    };
    let percent = rest
        .split_whitespace()
        .find_map(|word| word.strip_suffix('%')?.parse::<u8>().ok())
        .unwrap_or(0);
    (1..=of).contains(&step).then_some(Progress {
        step,
        of,
        percent: percent.min(100),
    })
}

/// The refs whose source could not be asked. Flatpak only warns about them and may still end with "Nothing to update".
pub fn parse_unchecked(errors: &str) -> Vec<String> {
    let start = "Treating remote fetch error as non-fatal since ";
    let mut refs: Vec<String> = errors
        .lines()
        .filter_map(|line| {
            line.split_once(start)?
                .1
                .split_once(" is already installed")
        })
        .filter(|(full_ref, _)| is_full_ref(full_ref))
        .map(|(full_ref, _)| full_ref.to_owned())
        .collect();
    refs.sort();
    refs.dedup();
    refs
}

/// The ids `ps --columns=application` lists.
pub fn parse_running(output: &str) -> Vec<String> {
    let mut ids: Vec<String> = output
        .lines()
        .map(str::trim)
        .filter(|id| plain(id))
        .map(str::to_owned)
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// Whether `mask` lists any pattern: indented lines; without one it says "No masked patterns".
pub fn parse_masks(output: &str) -> bool {
    output
        .lines()
        .any(|line| line.starts_with(' ') && !line.trim().is_empty())
}

/// What `explain` says when it finds no reason.
pub const NO_REASON: &str = "Flatpak gave no reason.";

/// Why Flatpak failed, for the user: its own words only when none of the usual reasons fits.
pub fn explain(errors: &str) -> String {
    let has = |texts: &[&str]| texts.iter().any(|text| errors.contains(text));
    if errors.starts_with(GARBLED) {
        return "Its list of changes does not look right, so it was left alone.".into();
    }
    if has(&[
        "Not enough disk space",
        "No space left on device",
        "min-free-space",
    ]) {
        return "There is not enough free space. Free some up and try again.".into();
    }
    if has(&["GPG", "signature"]) {
        return "The download's signature could not be verified, so it was not installed.".into();
    }
    if has(&[
        "Could not connect",
        "Could not resolve",
        "Couldn't resolve",
        "Unable to load summary",
        "While fetching",
        "While pulling",
        "Timeout was reached",
        "Timed out",
        "took too long", // this program's own words
    ]) {
        return "The download failed. Check the internet connection and try again.".into();
    }
    let words = errors
        .lines()
        .filter_map(|line| {
            ["Error:", "error:", "Warning:"]
                .iter()
                .find_map(|start| line.trim_start_matches("F: ").strip_prefix(start))
        })
        .map(clean)
        .find(|line| !line.is_empty() && !line.starts_with("Treating remote fetch error"));
    match words {
        Some(words) => format!("Flatpak says: {words}"),
        None if has(&["Treating remote fetch error"]) => {
            "There was no answer from its source. Try again later.".into()
        }
        None => NO_REASON.into(),
    }
}

#[cfg(test)]
#[path = "parse_tests.rs"]
mod tests;
