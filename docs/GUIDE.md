# Decky Flatpaks guide

Everything that does not fit in the [README](../README.md). New here? Start with [Installation](../README.md#installation) and [Quick start](../README.md#quick-start).

**Use it:** [Every screen](#using-decky-flatpaks) · [Troubleshooting](#troubleshooting) · [Updates](#updates)<br>
**Go deeper:** [What was tested](#what-was-tested) · [How it works](#how-it-works) · [Development](#development) · [Credits](#credits)

## Using Decky Flatpaks

### Updates of your apps

<p align="center"><img src="screenshots/updates.png" alt="The panel with three app updates, their versions and sizes" width="340"></p>

The first row says how many updates are waiting, the most there is to download, and when everything was last checked. Flatpak names the upper limit; often less is downloaded, because only changed parts are.

- **Update all** updates every app in the list and then the add-ons, one after another. Skipped apps, apps held back in Flatpak and apps replaced by another one are left out. If an app asks for new permissions, a window shows them first.
- **Check for updates** asks all sources again. Opening the panel does the same when the last check is older than 10 minutes.
- **Stop after this one**, while updates run, ends the queue after the current app. Automatic updates do not start the rest again before the next check.

While updates run, the panel shows which app is updated, its place in the queue and the percentage, also on the app's row in the list. The run ends with a short check, shown as **Almost done…**. You can close the menu during an update. The panel shows the same progress when you open it again. After the end, **Last update** lists what was updated, what was not and why, and which open apps have to be started again to use the new version.

**Available** lists the apps with their versions. "New build" means that the app changed but its version number did not, or that its source did not name the new one. An app installed both for the system and only for you appears twice, marked **(system)** and **(user)**.

**Add-ons** are the parts that apps share, such as graphics drivers. They are updated together. The translations and other parts of one app count as that app.

### One app

<p align="center"><img src="screenshots/app.png" alt="The page of one app that asks for a new permission" width="340"></p>

- **Update** updates only this app and what it needs.
- **Asks for new permissions** lists what the new version wants on top of what the app already has. The button is then **Allow and update**. If the source publishes yet another version with more permissions before the update starts, nothing is updated and the plugin says so. "permissions that could not be read" means that the app names them in an odd way, which may be an attempt to hide them. Update it only if you trust its source.
- **Skip this app** is the same switch as in [Skipped apps](#skipped-apps).
- **Add to Steam** and **Uninstall** are described [below](#installed-apps).

An app whose developers moved to another one is not switched over by the plugin. The page names the new app; switch to it in Discover in Desktop Mode.

### Installed apps

**Installed apps** lists every app, with its version and the space it takes. Each row opens the [page of that app](#one-app).

**Uninstall** asks first. An app that is open is not removed: close it and try again. Its settings and saved data stay in `~/.var/app/` in your home folder, so they are there when you install the app again. Parts that only this app used can be removed in [Unused add-ons](#unused-add-ons).

#### Add to Steam

**Add to Steam** puts the app in your Steam library, among the non-Steam games, so that Gaming Mode can start it. It has no artwork there. When you uninstall the app with this plugin, the shortcut goes too. A shortcut you made another way is left alone.

### Install an app

<p align="center"><img src="screenshots/search.png" alt="The search for a new app with its results" width="340"> <img src="screenshots/install.png" alt="An app before its installation: permissions, download size and source" width="340"></p>

Type a name or a few words and press **Search**. The first search may take a few seconds longer, because it downloads the list of apps. An app is found when its name, its ID or its short description has every word. Descriptions are mostly in English. The search covers all sources set up on the console, such as Flathub, and leaves out themes, plugins and other things that are not apps. It shows up to 40 results.

The page of an app shows what it does and, after a moment:

- **What it may use**: its permissions in Flatpak's own words, for example "network" or "file access: home".
- **Download**: the most that is downloaded, with a runtime the app needs and the console does not have yet.
- **Source**: where it comes from, and its ID. Several apps may have the same name; the ID tells them apart. When a source has several branches of one app, the branch is in brackets after the name.
- **Install for**, when there is a choice: **Everyone (system)** or **Only you (user)**.

**Install** agrees to the permissions on the screen. If the source has published a version that wants more in the meantime, nothing is installed and the plugin says so. You can close the menu during the download; a notification tells you how it ended. After that the page has the buttons of an installed app.

### Settings

<p align="center"><img src="screenshots/settings.png" alt="The settings: background checks, notifications, automatic updates and skipped apps" width="340"></p>

- **Check in the background**: **Never**, **Every 6 hours**, **Every 12 hours**, **Once a day** (the default) or **Once a week**. A check waits while a game runs or there is no network. One that was missed during sleep or while the console was off runs once, a few minutes later.
- **Notifications**: one message when a check finds something new and the panel is closed, whatever started the check, and how an automatic update ended. The same update is announced once. On from the start. An update you started yourself always says how it ended when the panel is closed.
- **Automatic updates**: after a background check the plugin also updates. Off from the start. It never begins during a game. When a game starts meanwhile, the current app is finished and the rest waits. An app that is open waits until you close it. An app that asks for new permissions waits for you, and a failed update is tried again after the next check.

### Skipped apps

The list in **Settings → Skipped apps** has every installed app. A skipped app is left out of **Update all**, automatic updates and notifications. You can still update it on its own page. This changes nothing in Flatpak, so Discover still offers the update.

### Unused add-ons

Shows what Flatpak itself says no app needs any more, with the size of each. **Remove** asks first and then removes exactly the listed add-ons. System and user add-ons are checked separately: when one of the two lists has changed in the meantime, nothing on it is removed and you see the new one. What was removed is downloaded again when an app needs it.

### About

The last row of the panel: the version, the license, Rayek's store and [updates of the plugin](#updates).

## Troubleshooting

| What you see | What to do |
|---|---|
| "Could not check for updates" | The text under it says why. The list and the date are from the last successful check |
| "Not checked" · "No answer from …" | That source did not answer. The rest was checked. Try again later |
| "… could not be checked. Flatpak says: …" | Flatpak cannot plan this app's update, for example because its runtime is offered nowhere any more. The other apps are not affected. Reinstall the app or ask its developers |
| "Its list of changes does not look right, so it was left alone." | The app's source gives Flatpak names that imitate its own output. The plugin does not agree to such an update |
| "Not in place: …" | These add-ons were not updated, the others were. The reason is next to them |
| "… is missing. …" | A shared part is not installed and the plugin cannot tell which runtime brings it. Updating in Discover in Desktop Mode installs it |
| "Cannot be checked" | These apps or add-ons come from the source in brackets, which was removed, is switched off or has no address, so nobody can say whether there is a new version. They still work. To get updates, turn the source on or add it again in Desktop Mode, or install the app from another source |
| "Not known" | The last check did not reach everything, or the app has no working source, so the plugin does not say that the app is up to date. The main page has the reason |
| "There is not enough free space. …" | Free some space, for example with **Unused add-ons**, and try again. The old version still works |
| "The download failed. …" | Check the network and update again. What was already downloaded is used |
| "Updated, but not all add-ons" · "It is updated, but not all of its add-ons are. …" | The app works in its new version. Update again later |
| "It is open. Close it and try again." | An app is uninstalled only while it is closed. Some apps keep running in the background after their window is closed |
| "This app is not offered any more. Search again." | The source was removed or switched off, or does not have the app now |
| "Not everything was searched" · "Not searched: …" | These sources did not answer. The results are from the others. After a minute a search asks them again; one that stays silent can keep it waiting for two and a half minutes |
| "Steam did not add it. Try again." | Steam did not take the shortcut. Restart Steam if it happens again |
| "Restart …" | The app was open during the update. The new version starts the next time |
| "Held back in Flatpak" | The app or add-on is masked. `flatpak mask` in a terminal in Desktop Mode lists the masks |
| "Something else is still running. …" | One thing runs at a time. Wait for the check or the update to end |
| "Flatpak is not installed on this console." | The plugin needs the system's `flatpak` |
| "The change could not be saved: …" | Make free space and try again. The setting stays as it was |
| "Settings could not be read. The existing file was kept." | Make `~/homebrew/settings/DeckyFlatpaks/settings.json` readable again and restart Decky. Until then the panel shows the defaults |
| "Decky Flatpaks unavailable" | Press **Try again** or restart Decky. **Updates** under it still works |

**Reporting a problem:** [open an issue](https://github.com/Rayekkk/DeckyFlatpaks/issues) with your device, SteamOS version, plugin version and the newest file from `~/homebrew/logs/DeckyFlatpaks/`.

## Updates

This is about the plugin itself. It asks GitHub for a newer release when it starts and then once a day. You can turn **Check automatically** off in **About**.

When there is a newer release, a row at the top of the panel opens **About**. **Hide update banner** in **About** removes that row; updates still show in **About** and in Decky's plugin list. **Update to &lt;version&gt;** saves its ZIP to your Downloads folder, checks it against the size and SHA-256 GitHub states, and opens Decky's install window. Confirm it to update. Your settings stay.

**Update channel** in **About** says which versions are offered: **Stable**, the default, only full releases; **Beta** also test versions such as `1.1.0-pre.1` before their full release. Back on **Stable** you keep the installed version until a newer full release is out.

## What was tested

On a Legion Go 2 with SteamOS 3.9.10, Flatpak 1.18.4 and Decky 4.0.0. Changes were made only to small test apps, most of them from a private source; the other apps on the console were only read.

- Updates in the user's installation through the plugin: progress, three apps and an add-on in one queue, an app that asks for a new permission left alone. No file there belonged to root afterwards.
- Updates in a system installation, run by the plugin's program on a separate copy.
- The backend killed at six moments of a download: no `flatpak` process stayed behind, and the app started in its old version each time.
- `flatpak` itself killed at 39 moments of an update, also while it installs: the app always started, in its old or its new version, and a later update finished.
- The source gone during a download, and the source gone during a check: both have their own message, and the other sources were checked.
- A full disk: every app kept its old version and the message names the cause.
- An app whose runtime is offered nowhere: only that app is reported, the others were updated.
- Automatic updates: nothing started while a simulated game ran, an open app was left alone, the rest was updated.
- Unused add-ons: exactly the listed one was removed.
- A small game from Flathub, from the search to the end, once for the system and once only for the user: installed, added to Steam and started from the library. The system one was not removed while it was open. Once closed, each was removed together with its shortcut, and the list of everything else installed was the same as before.
- Sources that refuse the connection or never answer: the first failed at once, the second had said nothing after 100 seconds. That is why each source is searched alone and has a time limit.
- An app that hides its new permissions behind odd names: they were shown, and the automatic update left it alone. An app that imitates Flatpak's own table was refused.
- At rest the backend used no measurable processor time, woke up about once in 45 seconds, and took 8 MB of memory.

Not checked: typing on the on-screen keyboard (it opens in the search field), installing an app that brings a new runtime through the panel, other handhelds, ARM devices, older versions of Flatpak, a real game during an update (a simulated one was used), a console put to sleep during a download, more than one user on the console, installations on an SD card, and updating the plugin from a real release.

## How it works

The plugin asks Flatpak and shows its answers. It has no list of apps of its own.

- **What is waiting** comes from the plan that `flatpak update` makes before it asks for confirmation. The plugin answers "no" there, so a check changes no app. Only this plan has everything: translations, new runtimes and new permissions. The numbers of new versions come from the catalogue of each source, which a check refreshes first when there is something to update.
- **An update** is the same command, answered with "yes" when the plan asks for nothing you have not seen. Afterwards the plugin compares what is installed instead of trusting the exit code.
- **A source that does not answer** makes Flatpak say that there is nothing to update. The plugin looks for its warning, so it can tell the two apart. Flatpak passes over apps whose source was removed or switched off, so the plugin compares them with the list of sources.
- **Names of permissions** come from the app itself, and Flatpak prints them as they are. What the plugin cannot read for certain counts as a new permission.
- **A search** first refreshes the local list of apps of each source, then asks for its apps. The answers are kept for 10 minutes.
- **A new app** goes the same way as an update: the plan of `flatpak install` is read, answered with "no" and shown, and only **Install** answers "yes" to a plan that asks for no more.
- **A removal** is agreed to only when the plan removes that app and installs nothing. Flatpak would remove an app that is open, so the plugin looks first.
- **Unused add-ons** come from Flatpak's own list, which also counts the apps in your user installation.

It runs as root, because SteamOS lets only root change the system installation in Gaming Mode. For your user installation the commands run as your user, so no file there ends up belonging to root. The panel can only name apps and sources, which the backend compares with what Flatpak has; it cannot pass commands or options.

Flatpak downloads from the sources you have set up, Flathub among them. The plugin itself connects only to GitHub, for [its own updates](#updates).

## Development

Requires Node.js 24, Rust through rustup (the toolchain and both musl targets are pinned in `backend/rust-toolchain.toml`) and Python 3.14.

```bash
npm ci --ignore-scripts --no-audit --no-fund
npm run typecheck      # frontend types
npm run test:frontend  # panel tests against a stand-in for Steam
npm run test:backend   # the panel calls only methods the backend has
npm run test:rust      # backend: format, clippy, tests, cargo deny
npm run build          # compile the frontend and the backend for x86_64 and aarch64
npm run package        # create artifacts/DeckyFlatpaks-<version>.zip and its .sha256
npm run check          # all of the above
```

Install the result through Decky's **Install Plugin from ZIP**. Steam and Flatpak are stand-ins in the tests, so a change to what the plugin asks Flatpak for still needs a check on a handheld.

The code shared with my other Decky plugins comes from [DeckyKit-RS](https://github.com/Rayekkk/DeckyKit-RS) at one tag, named in `package.json`, `backend/Cargo.toml` and `.github/workflows/`.

## Credits

- [Decky Loader](https://decky.xyz) and [@decky/ui](https://github.com/SteamDeckHomebrew/decky-frontend-lib) - the plugin loader and the interface library
- [Flatpak](https://flatpak.org) - does the work

Component licenses are listed in [NOTICE](../NOTICE).
