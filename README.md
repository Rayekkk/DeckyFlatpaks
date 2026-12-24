<p><img src="docs/banner.png" alt="Decky Flatpaks: Flatpak updates and management in Gaming Mode" width="100%"></p>

<div align="center">

[![Release](https://img.shields.io/github/v/release/Rayekkk/DeckyFlatpaks?label=release&style=flat-square&logoColor=white&logo=github&color=C2410C)](https://github.com/Rayekkk/DeckyFlatpaks/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Rayekkk/DeckyFlatpaks/total?label=downloads&style=flat-square&logoColor=white&color=15803D&logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0iI2ZmZiI%2BPHBhdGggZD0iTTkgMmg2djhoNWwtOCA4LTgtOGg1ek0zIDIwaDE4djJIM3oiLz48L3N2Zz4%3D)](https://github.com/Rayekkk/DeckyFlatpaks/releases)
[![Last commit](https://img.shields.io/github/last-commit/Rayekkk/DeckyFlatpaks?label=last%20commit&style=flat-square&logoColor=white&logo=git&color=0969DA)](https://github.com/Rayekkk/DeckyFlatpaks/commits/main)
[![License](https://img.shields.io/github/license/Rayekkk/DeckyFlatpaks?label=license&style=flat-square&logoColor=white&logo=opensourceinitiative&color=9A6700)](LICENSE)<br>
[![Tested on](https://img.shields.io/badge/tested_on-Legion_Go_2-6E40C9?style=flat-square&logoColor=white&logo=lenovo)](#requirements)
[![SteamOS 3.9.10](https://img.shields.io/badge/SteamOS-3.9.10-0E7490?style=flat-square&logoColor=white&logo=steam)](#requirements)

**A Decky plugin that updates, installs and removes Flatpak apps on SteamOS without going to Desktop Mode.** It shows what is waiting and how much there is to download, and can check or update by itself while you do not play. A new app can be added to your Steam library, so it starts in Gaming Mode.

[Features](#features) · [Requirements](#requirements) · [Installation](#installation) · [Quick start](#quick-start) · [Common problems](#common-problems) · [Documentation](#documentation)

</div>

<table>
<tr>
<td align="center" width="25%"><a href="docs/screenshots/updates.png"><img src="docs/screenshots/updates.png" alt="The panel with three app updates, their versions and sizes"></a><br><a href="docs/GUIDE.md#updates-of-your-apps">Updates</a></td>
<td align="center" width="25%"><a href="docs/screenshots/app.png"><img src="docs/screenshots/app.png" alt="The page of one app that asks for a new permission"></a><br><a href="docs/GUIDE.md#one-app">One app</a></td>
<td align="center" width="25%"><a href="docs/screenshots/search.png"><img src="docs/screenshots/search.png" alt="The search for a new app with its results"></a><br><a href="docs/GUIDE.md#install-an-app">Search</a></td>
<td align="center" width="25%"><a href="docs/screenshots/install.png"><img src="docs/screenshots/install.png" alt="An app before its installation: permissions, download size and source"></a><br><a href="docs/GUIDE.md#install-an-app">Install an app</a></td>
</tr>
</table>

## Features

| Feature | What you can do |
|---|---|
| **[Updates](docs/GUIDE.md#updates-of-your-apps)** | See the updates of all your apps, installed for the system or only for you, with versions and the most there is to download |
| **[Update all or one](docs/GUIDE.md#updates-of-your-apps)** | Update everything with one press, or a single app. Each app gets its own result, and one that fails does not stop the others |
| **[New permissions](docs/GUIDE.md#one-app)** | See which new permissions an update asks for before you agree to it |
| **[Background checks](docs/GUIDE.md#settings)** | Get one notification when there is something new. On from the start, once a day |
| **[Automatic updates](docs/GUIDE.md#settings)** | Let the plugin update by itself, never during a game and never an app that is open. Off from the start |
| **[Skipped apps](docs/GUIDE.md#skipped-apps)** | Leave out the apps you do not want to update |
| **[Install an app](docs/GUIDE.md#install-an-app)** | Search Flathub and your other sources, see what an app may use and how much it downloads, then install it |
| **[Uninstall an app](docs/GUIDE.md#installed-apps)** | Remove an app that is not open. Its settings and saved data stay |
| **[Add to Steam](docs/GUIDE.md#add-to-steam)** | Put an app in your Steam library, so that Gaming Mode can start it |
| **[Unused add-ons](docs/GUIDE.md#unused-add-ons)** | Look at what no app uses any more, then remove it |

**Safety:** an update that is cut short leaves the old version working. The plugin says an app is updated only after it has checked that the new version is in place, and it never says "up to date" when a source did not answer. It does not touch the data of your apps.

## Requirements

| Requirement | Details |
|---|---|
| **Device** | A SteamOS handheld. Tested on the **Legion Go 2** |
| **System** | SteamOS in Gaming Mode, tested on 3.9.10 with its Flatpak 1.18.4 |
| **Plugin loader** | The newest stable [Decky Loader](https://decky.xyz), tested on 4.0.0 |
| **Extra packages** | None |

Not checked yet: other handhelds, ARM devices, older versions of Flatpak, a console put to sleep during a download, and an update of the plugin from a real release. [The full list](docs/GUIDE.md#what-was-tested)

## Installation

### From Rayek's store (recommended)

1. In Gaming Mode, open **Quick Access Menu → Decky → Settings → General**.
2. Set **Store channel** to **Custom** and paste this address:

   ```
   https://decky.rayek.workers.dev
   ```

3. Open Decky's **Store** tab and install **Decky Flatpaks**.

Plugins from the official store stay installed, but get no update offers while this channel is selected. To go back, set **Store channel** to **Default**.

### From a ZIP file

1. Download `DeckyFlatpaks-<version>.zip` from [Releases](https://github.com/Rayekkk/DeckyFlatpaks/releases).
2. In **Decky → Settings → General**, turn on **Developer mode**.
3. Open **Developer**, choose **Install Plugin from ZIP** and select the file.

### Updating and uninstalling

- **Update:** open **About → Check for updates** and choose **Update to &lt;version&gt;**. Nothing is installed without your confirmation. Your settings stay.
- **Uninstall:** remove Decky Flatpaks in **Decky Settings → Plugins**. Your apps stay as they are. The settings stay in `~/homebrew/settings/DeckyFlatpaks/` and the last check in `~/homebrew/data/DeckyFlatpaks/`; delete both folders to remove them too.

## Quick start

1. Open the Quick Access Menu, go to Decky and choose **Decky Flatpaks**. It checks for updates by itself.
2. Press **Update all**. If an app asks for new permissions, you see them first.
3. Close the menu if you like: the update goes on, and a notification tells you how it ended.
4. To get a new app, open **Install an app**, search for it and press **Install**. Then press **Add to Steam** to start it from your library.
5. In **Settings**, choose how often to check, and turn on **Automatic updates** if you want them.

## Common problems

| What you see | What to do |
|---|---|
| "Could not check for updates" | The text under it says why. Without an answer from the network, the list stays as it was at the last successful check |
| "Not checked" · "No answer from …" | That source did not answer. Everything else was checked. Try again later |
| "There is not enough free space. …" | Free some space, for example with **Unused add-ons**, and try again |
| "Restart …" after an update | The app was open. It uses the new version the next time you start it |
| "It is open. Close it and try again." | An app is uninstalled only while it is closed |
| An app says "Held back in Flatpak" | It is masked in Flatpak itself (`flatpak mask`). The plugin respects that |

More answers are in the [full guide](docs/GUIDE.md#troubleshooting). Still stuck? [Open an issue](https://github.com/Rayekkk/DeckyFlatpaks/issues) with your device, SteamOS version and the version of Decky Flatpaks.

## Documentation

- [Guide](docs/GUIDE.md): every screen and option, from the [list of updates](docs/GUIDE.md#updates-of-your-apps) and [installing apps](docs/GUIDE.md#install-an-app) to the [settings](docs/GUIDE.md#settings)
- [Troubleshooting](docs/GUIDE.md#troubleshooting) and [what was tested](docs/GUIDE.md#what-was-tested)
- [How it works](docs/GUIDE.md#how-it-works): why it runs as root, and what it asks Flatpak for
- [Updates of the plugin](docs/GUIDE.md#updates) and [changelog](CHANGELOG.md)
- [Building from source](docs/GUIDE.md#development)

## AI disclosure

Most of this code was written by AI. What I tested, and what I haven't, is listed under [Requirements](#requirements), and every release is in the [changelog](CHANGELOG.md). I'm an IT engineer, I know what this code does, and I run it on my own hardware. Bugs are on me, not the AI.

## About this project

Released under [GPL-3.0-or-later](LICENSE) with [additional terms](ADDITIONAL-TERMS.md). The logo and banner are not covered by it, see [NOTICE](NOTICE). Thanks to the [people and projects](docs/GUIDE.md#credits) it builds on. Not affiliated with Valve or Flatpak.
