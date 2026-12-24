// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// An app's shortcut in the Steam library, without which Gaming Mode cannot start it. Nothing about it is saved: a shortcut
// is known by the exact command it runs, so one the user made another way is never taken for the plugin's.

type Shortcuts = {
  AddShortcut?(name: string, program: string, folder: string, options: string): Promise<number>;
  SetShortcutName?(id: number, name: string): void;
  SetShortcutLaunchOptions?(id: number, options: string): void;
  RemoveShortcut?(id: number): void;
  RegisterForAppDetails(id: number, callback: (details: Details | null) => void): { unregister?(): void } | (() => void);
};
type Details = { strShortcutExe?: string; strShortcutLaunchOptions?: string };
type Overview = { appid: number; app_type: number };

const PROGRAM = "/usr/bin/flatpak";
const SHORTCUT = 0x40000000;  // Steam's app_type of what is not from Steam

const steam = () => window.SteamClient?.Apps as unknown as Shortcuts | undefined;
const library = () => (window as unknown as { appStore?: { allApps?: Overview[] } }).appStore?.allApps;

/** Whether this Steam can do it at all. */
export const canAdd = () => !!steam()?.AddShortcut && Array.isArray(library());

/** `system:app/<id>/<arch>/<branch>` as the options that start exactly this app. */
export const command = (key: string): string => {
  const [scope, ref] = key.split(":"), [, id, arch, branch] = ref.split("/");
  return `run --${scope} --arch=${arch} --branch=${branch} ${id}`;
};

const wait = (ms: number) => new Promise<void>(done => setTimeout(done, ms));

const details = (id: number) => new Promise<Details | null>(done => {
  let off: ReturnType<Shortcuts["RegisterForAppDetails"]> | undefined;
  const end = (found: Details | null) => {
    done(found);
    // Steam may answer before it returns the way to stop
    setTimeout(() => typeof off === "function" ? off() : off?.unregister?.(), 0);
  };
  off = steam()!.RegisterForAppDetails(id, end);
  setTimeout(() => end(null), 3000);
});

const runs = (found: Details | null, key: string) =>
  found?.strShortcutExe?.replace(/"/g, "") === PROGRAM && found.strShortcutLaunchOptions === command(key);

/** The shortcuts that start this app. */
export const shortcuts = async (key: string): Promise<number[]> => {
  if (!canAdd()) return [];
  const ids = library()!.filter(app => app.app_type === SHORTCUT).map(app => app.appid);
  const found = await Promise.all(ids.map(details));
  return ids.filter((_, i) => runs(found[i], key));
};

/** Adds the app to the library; whether it is there. */
export const addShortcut = async (key: string, name: string): Promise<boolean> => {
  if ((await shortcuts(key)).length) return true;
  const id = await steam()!.AddShortcut!(name, PROGRAM, "/usr/bin/", command(key));
  // Steam takes the program for the name and drops the options, and hears of changes only once it knows the shortcut
  for (let turn = 0; turn < 10; turn++) {
    await wait(500);
    steam()!.SetShortcutName?.(id, name);
    steam()!.SetShortcutLaunchOptions?.(id, command(key));
    if (runs(await details(id), key)) return true;
  }
  steam()!.RemoveShortcut?.(id);
  return false;
};

/** Removes the shortcuts of an app that is gone. */
export const removeShortcuts = async (key: string) => {
  for (const id of await shortcuts(key)) steam()!.RemoveShortcut?.(id);
};
