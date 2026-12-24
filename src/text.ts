// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// What the panel says about the backend's state, apart from the panel so that it can be read and tested in one place.
import type { App, Done, Item, Job, Notice, State, What } from "./store";

const count = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

/** Decimal, as Flatpak counts. */
export const size = (bytes: number): string => {
  if (bytes < 1e6) return `${Math.max(1, Math.round(bytes / 1e3))} kB`;
  if (bytes < 1e9) return `${(bytes / 1e6).toFixed(bytes < 1e7 ? 1 : 0)} MB`;
  return `${(bytes / 1e9).toFixed(1)} GB`;
};

const ago = (seconds: number): string => {
  if (seconds < 60) return "just now";
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min ago`;
  if (seconds < 48 * 3600) return `${Math.floor(seconds / 3600)} h ago`;
  return `${Math.floor(seconds / 86400)} days ago`;
};

/** "A", "A and B", "A, B, and 3 more". */
export const names = (list: string[]): string => {
  if (list.length <= 2) return list.join(" and ");
  const rest = list.length - 2;
  return `${list[0]}, ${list[1]}, and ${rest === 1 ? list[2] : `${rest} more`}`;
};

/** Another build of the same version has no number to show, nor one its source did not name. */
export const change = ({ version, new_version }: Pick<Item, "version" | "new_version">): string =>
  !new_version ? "New build" : version ? `${version} → ${new_version}` : new_version;

/** Flatpak names the most that may be downloaded; usually it is less. */
export const upTo = (bytes: number): string => bytes ? `up to ${size(bytes)}` : "";

const join = (...parts: Array<string | false | undefined>) => parts.filter(Boolean).join(" · ");

/** The same app in the other installation needs telling apart. */
export const appName = (app: { name: string; scope: string | null; both: boolean }) =>
  app.both ? `${app.name} (${app.scope})` : app.name;

/** On the row of what is updated now. */
export const nowLine = (job: Job | null, key: string): string =>
  job?.kind === "update" && job.key === key ? join("Updating…", job.percent != null && `${job.percent}%`) : "";

export const appLine = (app: App): string => join(
  app.held ? "Held back in Flatpak" : app.replaced ? "Replaced by another app" : app.skipped && "Skipped",
  change(app), upTo(app.size),
  !!app.permissions.length && "New permissions");

/** What "Update all" stands for. */
export const ready = (state: State) => state.apps.filter(a => !a.skipped && !a.held && !a.replaced);
export const addonItems = (state: State) => state.addons.flatMap(group => group.items);
export const total = (items: Array<{ size: number }>) => items.reduce((sum, item) => sum + item.size, 0);

const checkedLine = (state: State): string =>
  state.checked_at ? `Checked ${ago(state.now - state.checked_at)}` : "Not everything has been checked yet";

/** The first row: what the user came for. `warn` when it is not known whether everything is up to date. */
export const status = (state: State): { title: string; text: string; warn?: boolean } => {
  const apps = ready(state), addons = addonItems(state), bytes = total(apps) + total(addons);
  const what = join(!!apps.length && count(apps.length, "app update"), !!addons.length && count(addons.length, "add-on update"));
  const found = what && join(what, upTo(bytes));
  if (!state.tried_at) return { title: "Not checked yet", text: "Check for updates to see what is new." };
  if (state.error) {
    const last = state.checked_at ? `Last successful check: ${ago(state.now - state.checked_at)}.` : "";
    return { title: "Could not check for updates", text: [state.error, last, found && `Known before: ${found}.`].filter(Boolean).join(" "), warn: true };
  }
  if (what) return { title: what, text: join(upTo(bytes), checkedLine(state)).replace(/^u/, "U") };
  if (state.problems.length) return { title: "Not everything was checked", text: `No updates in the rest. ${state.checked_at ? `Last full check: ${ago(state.now - state.checked_at)}.` : ""}`.trim(), warn: true };
  const left = state.apps.length + state.held_addons.length + state.unreachable.length;
  return { title: left ? "Nothing else to update" : "Everything is up to date", text: checkedLine(state) };
};

/** What nobody can check: all of it by name, one line for each source. */
export const unreachable = (state: State): string[] => {
  const sources = [...new Set(state.unreachable.map(item => item.source))];
  return sources.map(source => {
    const items = state.unreachable.filter(item => item.source === source).map(item => item.name);
    // two branches of one add-on have one name
    return `${[...new Set(items)].join(", ")}. No working source${source && ` (${source})`}.`;
  });
};

/** The check at the end of a run belongs to it: what is on the list is not certain before. */
export const finishing = (state: State) => state.job?.kind === "check" && state.job.total > 0;

export const jobLine = (state: State): { title: string; text: string } => {
  const job = state.job!;
  if (job.kind === "check") return finishing(state) ? { title: "Almost done…", text: "Checking what is left" } : { title: "Checking for updates…", text: "" };
  if (job.kind === "unused") return { title: "Looking for unused add-ons…", text: "" };
  if (job.kind === "remove") return { title: "Removing unused add-ons…", text: "" };
  if (job.kind === "look") return { title: "Reading what it needs…", text: "" };
  if (job.kind === "uninstall") return { title: `Uninstalling ${job.name}…`, text: "" };
  const place = job.total > 1 ? `${job.index} of ${job.total}` : "";
  return { title: job.kind === "install" ? `Installing ${job.name}…` : job.name ? `Updating ${job.name}…` : "Updating…",
    text: join(place, job.percent == null ? "Preparing" : `${job.percent}%`, job.stopping && "Stops after this one") };
};

/** How a run is called, and what is said of an app it was done with, only in part, or not at all. */
export const RUNS: Record<What, { title: string; done: string; partial: string; failed: string }> = {
  update: { title: "Last update", done: "Updated", partial: "Updated, but not all add-ons", failed: "Not updated" },
  install: { title: "Last installation", done: "Installed", partial: "Installed, but not all add-ons", failed: "Not installed" },
  uninstall: { title: "Last removal", done: "Uninstalled", partial: "", failed: "Not uninstalled" },
};
export const trouble = (done: Done) => RUNS[done.kind][done.partial ? "partial" : "failed"];

export const INTERVALS: Array<{ data: number; label: string }> = [
  { data: 0, label: "Never" }, { data: 6, label: "Every 6 hours" }, { data: 12, label: "Every 12 hours" },
  { data: 24, label: "Once a day" }, { data: 168, label: "Once a week" },
];

/** A notice of the backend as the toast's text. */
export const noticeText = (notice: Notice): string => {
  if (notice.kind === "available") {
    const addons = notice.addons ? count(notice.addons, "add-on update") : "";
    if (!notice.apps.length) return `${addons} available.`;
    return `Updates for ${names(notice.apps)}${addons && `, and ${addons}`}.`;
  }
  const { done } = RUNS[notice.what];
  return [
    notice.done.length && `${done} ${names(notice.done)}.`,
    notice.partial.length && `Not all add-ons of ${names(notice.partial)} were ${done.toLowerCase()}.`,
    notice.failed.length && `Could not ${notice.what} ${names(notice.failed)}.`,
    notice.restart.length && `Restart ${names(notice.restart)} to use the new version.`,
  ].filter(Boolean).join(" ");
};
