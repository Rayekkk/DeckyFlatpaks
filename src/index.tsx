// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
import { callable, definePlugin } from "@decky/api";
import { Field, PanelSection, PanelSectionRow, ProgressBar, staticClasses, TextField, useQuickAccessVisible } from "@decky/ui";
import { AboutPage, UpdateBanner, UpdateChannel, UpdateCheck, UpdateController, UpdateDownload, UpdateSection } from "@rayek/deckykit/frontend/about";
import { ActionButton, colors, confirmAction, Icon, infoRow, notify, PageHeader, PageShell, SectionLink, Select, statusPlaceholder, Switch, useKeptState } from "@rayek/deckykit/frontend/ui";
import { FC, ReactNode, useEffect, useRef, useState } from "react";
import { addShortcut, canAdd, shortcuts } from "./steam";
import { App, Listed, NAME, Offer, State, Store, View } from "./store";
import { addonItems, appLine, appName, change, finishing, INTERVALS, jobLine, names, nowLine, ready, RUNS, size, status, total, trouble, unreachable, upTo } from "./text";

declare const __PLUGIN_VERSION__: string;  // plugin.json's version, put in place by rollup.config.js

const checkUpdates = callable<[channel?: UpdateChannel], UpdateCheck>("updates_check");
const downloadUpdate = callable<[version: string, channel?: UpdateChannel], UpdateDownload>("updates_download");

type Page = { at: "main" | "addons" | "settings" | "skipped" | "unused" | "about" | "apps" | "search" }
  | { at: "app"; key: string; name: string; from: "main" | "apps" | "search" } | { at: "offer"; ref: string; name: string };
type Props = { store: Store; view: View; state: State };

const warn = (text: string) => <span style={{ color: colors.warning }}>{text}</span>;

/** A control's text, with the reason under it when its last change was refused. */
const described = (text: ReactNode, refused?: string): ReactNode =>
  refused ? <>{text}<div role="alert" style={{ color: colors.error }}>{refused}</div></> : text;

const BoxIcon = <><path d="M12 3l8 4.5v9L12 21l-8-4.5v-9z" /><path d="M4 7.5l8 4.5 8-4.5M12 12v9" /></>;
const PartsIcon = <><rect x="4" y="4" width="7" height="7" rx="1" /><rect x="13" y="13" width="7" height="7" rx="1" /><path d="M13 7.5h7M4 16.5h7" /></>;
const GearIcon = <><path d="M4 7h9m5 0h2M4 17h2m5 0h9" /><circle cx="15.5" cy="7" r="2.5" /><circle cx="8.5" cy="17" r="2.5" /></>;
const BroomIcon = <path d="M5 7h14M9 7V4h6v3m-8 0l1 13h8l1-13" />;
const AppsIcon = <><rect x="4" y="4" width="7" height="7" rx="1" /><rect x="13" y="4" width="7" height="7" rx="1" /><rect x="4" y="13" width="7" height="7" rx="1" /><rect x="13" y="13" width="7" height="7" rx="1" /></>;
const SearchIcon = <><circle cx="11" cy="11" r="6.5" /><path d="M16 16l4.5 4.5" /></>;
const InfoIcon = <><circle cx="12" cy="12" r="9" /><path d="M12 11v6m0-10h.01" /></>;

/** Starts an update. New permissions are shown and agreed to first.
 *  deliberate: the only question before an action that deletes nothing, because it gives an app more access. */
const startUpdate = (store: Store, keys: string[], apps: App[], shown = false) => {
  const asking = apps.filter(app => app.permissions.length);
  // as shown now: a check while the window is open may find more
  const accepted = asking.length ? Object.fromEntries(asking.map(app => [app.key, app.permissions])) : null;
  if (!accepted || shown) return void store.update(keys, accepted);
  confirmAction(`Allow new permissions for ${names(asking.map(appName))}?`,
    <div style={{ whiteSpace: "pre-line" }}>{asking.map(app => `${appName(app)}: ${app.permissions.join(", ")}`).join("\n")}</div>,
    "Allow and update", () => void store.update(keys, accepted));
};

const JobRow: FC<Props> = ({ store, state }) => {
  const job = state.job!, line = jobLine(state), percent = job.kind === "check" ? null : job.percent;
  return <>
    <PanelSectionRow>
      <Field label={line.title} description={line.text} childrenLayout="below" childrenContainerWidth="max" bottomSeparator="none" focusable>
        <ProgressBar indeterminate={percent == null} nProgress={percent ?? 0} focusable={false} />
      </Field>
    </PanelSectionRow>
    {job.kind === "update" && job.index < job.total && <PanelSectionRow>
      <ActionButton disabled={job.stopping} onClick={() => void store.stopQueue()}>{job.stopping ? "Stopping…" : "Stop after this one"}</ActionButton>
    </PanelSectionRow>}
  </>;
};

/** How the last run ended, until the next check by hand. */
const Results: FC<{ state: State }> = ({ state }) => {
  const done = state.results.filter(r => r.ok), failed = state.results.filter(r => !r.ok), restart = state.results.filter(r => r.restart);
  if (!state.results.length) return null;
  return <PanelSection title={RUNS[state.results[0].kind].title}>
    {failed.map(r => <div key={r.key}>{infoRow(warn(`${trouble(r)}: ${r.name}`), r.error)}</div>)}
    {!!restart.length && infoRow(`Restart ${names(restart.map(r => r.name))}`, "The new version starts the next time you open it.")}
    {!!done.length && infoRow(RUNS[done[0].kind].done, done.map(r => r.name).join(", "))}
  </PanelSection>;
};

const Main: FC<Props & { left: string; open(page: Page): void }> = ({ store, view, state, left, open }) => {
  const visible = useQuickAccessVisible();
  const apps = ready(state), parts = addonItems(state), now = status(state);
  // a check leaves on the screen what is known, unless that is nothing
  const checking = state.job?.kind === "check" && !!state.tried_at && !finishing(state), busy = !!state.job && !checking;
  const keys = [...apps.map(app => app.key), ...state.addons.map(group => group.key)];
  // the row of an updated app is gone, so the D-pad goes to one that is always there
  const rows = [...state.apps.map(app => app.key), ...(parts.length ? ["addons"] : []), "apps", "search", "settings", "unused", "about"];
  const back = !left || rows.includes(left) ? left : "settings";
  return <>
    <PanelSection title="Updates">
      {busy ? <JobRow store={store} view={view} state={state} />
        : infoRow(now.warn ? warn(now.title) : now.title, now.text)}
      {!busy && !!keys.length && <PanelSectionRow>
        <ActionButton disabled={checking || !!view.starting} description={view.refused.update && described("", view.refused.update)}
          onClick={() => startUpdate(store, keys, apps)}>{view.starting === "update" ? "Starting…" : "Update all"}</ActionButton>
      </PanelSectionRow>}
      {!busy && <PanelSectionRow>
        <ActionButton description={view.refused.check && described("", view.refused.check)}
          onClick={() => void store.check()}>{checking ? "Checking for updates…" : "Check for updates"}</ActionButton>
      </PanelSectionRow>}
      {state.problems.map(problem => <div key={problem}>{!state.error && infoRow(warn("Not checked"), problem)}</div>)}
    </PanelSection>
    <Results state={state} />
    {!!(state.apps.length || parts.length || state.held_addons.length || state.unreachable.length) && <PanelSection title="Available">
      {state.apps.map(app => <SectionLink key={app.key} title={appName(app)} icon={BoxIcon} description={nowLine(state.job, app.key) || appLine(app)}
        focus={back === app.key && visible} onOpen={() => open({ at: "app", key: app.key, name: appName(app), from: "main" })} />)}
      {!!parts.length && <SectionLink title="Add-ons" icon={PartsIcon} focus={back === "addons" && visible}
        description={state.addons.map(group => nowLine(state.job, group.key)).find(Boolean) || `${parts.length} · ${upTo(total(parts))}`} onOpen={() => open({ at: "addons" })} />}
      {!!state.held_addons.length && infoRow("Add-ons held back in Flatpak", names(state.held_addons))}
      {unreachable(state).map(line => <div key={line}>{infoRow("Cannot be checked", line)}</div>)}
    </PanelSection>}
    <PanelSection title="Apps">
      <SectionLink title="Installed apps" icon={AppsIcon} focus={back === "apps" && visible} onOpen={() => open({ at: "apps" })}
        description={String(state.installed.filter(app => app.installed).length)} />
      <SectionLink title="Install an app" icon={SearchIcon} focus={back === "search" && visible} onOpen={() => open({ at: "search" })}
        description="Search by name" />
    </PanelSection>
    <PanelSection title="More">
      <SectionLink title="Settings" icon={GearIcon} focus={back === "settings" && visible} onOpen={() => open({ at: "settings" })}
        description={`${INTERVALS.find(i => i.data === state.settings.interval)?.label} · automatic updates ${state.settings.auto && state.settings.interval ? "on" : "off"}`} />
      <SectionLink title="Unused add-ons" icon={BroomIcon} focus={back === "unused" && visible} onOpen={() => open({ at: "unused" })}
        description="Free up space" />
      <SectionLink title="About" icon={InfoIcon} focus={back === "about" && visible} onOpen={() => open({ at: "about" })}
        description={`Version ${state.version} · updates`} />
    </PanelSection>
  </>;
};

/** The way to start the app in Gaming Mode. */
const SteamRow: FC<{ app: { key: string; name: string } }> = ({ app }) => {
  const [added, setAdded] = useState<boolean | null>(null), [busy, setBusy] = useState(false), [error, setError] = useState("");
  useEffect(() => {
    let here = true;
    shortcuts(app.key).then(found => { if (here) setAdded(found.length > 0); }, console.warn);
    return () => { here = false; };
  }, [app.key]);
  if (added == null || !canAdd()) return null;
  if (added) return infoRow("In your Steam library", "Start it from there, under Non-Steam.");
  const add = async () => {
    setBusy(true);
    setError("");
    const done = await addShortcut(app.key, app.name).catch(() => false);
    setBusy(false);
    if (done) setAdded(true); else setError("Steam did not add it. Try again.");
  };
  return <PanelSectionRow>
    <ActionButton disabled={busy} onClick={() => void add()} description={described("Then it starts in Gaming Mode like a game.", error)}>
      {busy ? "Adding…" : "Add to Steam"}</ActionButton>
  </PanelSectionRow>;
};

const AppPage: FC<Props & { page: { key: string; name: string } }> = ({ store, view, state, page }) => {
  const app = state.apps.find(a => a.key === page.key);
  const done = state.results.find(r => r.key === page.key);
  const mine = state.job?.key === page.key;
  const known = state.installed.find(a => a.key === page.key), skipped = known?.skipped ?? false;
  const remove = () => confirmAction(`Uninstall ${page.name}?`,
    "Its settings and saved data stay on the console. A shortcut this plugin added to Steam is removed too.",
    "Uninstall", () => void store.uninstall(page.key), { destructive: true });
  const failed = !!done && !done.ok, unsure = !!state.error || !!state.problems.length;
  return <PanelSection>
    {mine ? <JobRow store={store} view={view} state={state} /> : <>
      {failed && infoRow(warn(trouble(done)), done.error)}
      {done?.partial && done.restart && infoRow(`Restart ${done.name}`, "The new version starts the next time you open it.")}
      {app ? infoRow("Update", [change(app), upTo(app.size)].filter(Boolean).join(" · "))
        : !known?.installed ? infoRow("Not installed any more")
        : done?.kind === "install" ? infoRow("Installed", known.version || undefined)
        : done?.ok ? infoRow("Up to date", done.restart ? "Restart the app to use the new version." : undefined)
        : state.unreachable.some(item => item.key === page.key) ? infoRow("Not known", "It has no working source.")
        : unsure ? infoRow(warn("Not known"), "Not everything was checked. The main page says why.")
        : !failed && infoRow("Up to date", known.version || undefined)}
      {app?.held && infoRow("Held back in Flatpak", "This console's Flatpak settings say not to update it (flatpak mask).")}
      {app?.replaced && infoRow(warn("Replaced by another app"), `Its developers moved to ${app.replaced}. Switch to it in Discover in Desktop Mode.`)}
      {app && !!app.permissions.length && infoRow(warn("Asks for new permissions"), app.permissions.join(", "))}
      {app && !app.held && !app.replaced && <PanelSectionRow>
        <ActionButton disabled={!!state.job || !!view.starting} description={view.refused.update && described("", view.refused.update)}
          onClick={() => startUpdate(store, [app.key], [app], true)}>{view.starting === "update" ? "Starting…" : app.permissions.length ? "Allow and update" : "Update"}</ActionButton>
      </PanelSectionRow>}
    </>}
    {(known?.installed || skipped) && <PanelSectionRow>
      <Switch label="Skip this app" checked={skipped} onChange={on => store.setSkipped(page.key, on)}
        description={described("Left out of Update all, automatic updates, and notifications.", view.refused[page.key])} />
    </PanelSectionRow>}
    {known?.installed && !mine && <>
      <SteamRow app={{ key: page.key, name: appName(known) }} />
      <PanelSectionRow>
        <ActionButton disabled={!!state.job || !!view.starting} onClick={remove}
          description={described(known.size ? `Takes ${size(known.size)}` : undefined, view.refused.uninstall)}>{view.starting === "uninstall" ? "Starting…" : "Uninstall"}</ActionButton>
      </PanelSectionRow>
    </>}
  </PanelSection>;
};

const AppsPage: FC<Props & { left: string; open(page: Page): void }> = ({ state, left, open }) => {
  const visible = useQuickAccessVisible(), apps = state.installed.filter(app => app.installed);
  return <PanelSection>
    {!apps.length && infoRow("No Flatpak apps found", "Check for updates on the main page first.")}
    {apps.map(app => <SectionLink key={app.key} title={appName(app)} focus={left === app.key && visible}
      description={[app.version, app.size ? size(app.size) : "", app.skipped && "Skipped"].filter(Boolean).join(" · ")}
      onOpen={() => open({ at: "app", key: app.key, name: appName(app), from: "apps" })} />)}
  </PanelSection>;
};

const SearchPage: FC<Props & { left: string; open(page: Page): void }> = ({ store, view, state, left, open }) => {
  const visible = useQuickAccessVisible();
  const { text, busy, found } = view.search;
  const own = (app: Listed) => state.installed.find(known => known.installed && app.places.some(place => place.key === known.key));
  // the page of an installed app stays with that copy, also once it is removed
  const next = (app: Listed): Page => {
    const known = own(app);
    return known ? { at: "app", key: known.key, name: appName(known), from: "search" } : { at: "offer", ref: app.ref, name: app.name };
  };
  return <>
    <PanelSection>
      <PanelSectionRow>
        <TextField label="Name or a few words" value={text} onChange={event => store.type(event.target.value)}
          onKeyDown={event => { if (event.key === "Enter") void store.search(); }} />
      </PanelSectionRow>
      <PanelSectionRow>
        <ActionButton disabled={busy || !text.trim()} onClick={() => void store.search()}
          description={view.refused.search && described("", view.refused.search)}>{busy ? "Searching…" : "Search"}</ActionButton>
      </PanelSectionRow>
    </PanelSection>
    {found && <PanelSection title="Results">
      {found.problem && infoRow(warn("Not everything was searched"), found.problem)}
      {!found.items.length && !found.problem && infoRow("Nothing found", "Try another word. App descriptions are in English.")}
      {found.items.map(app => <SectionLink key={app.ref} title={app.name} focus={left === app.ref && visible}
        description={[own(app) && "Installed", app.description].filter(Boolean).join(" · ")}
        onOpen={() => open(next(app))} />)}
      {!!found.more && infoRow(`${found.more} more`, "Add a word to narrow the search.")}
    </PanelSection>}
  </>;
};

/** An app that may be installed: nothing is, before what it asks for was on the screen. */
const OfferPage: FC<Props & { page: { ref: string; name: string } }> = ({ store, view, state, page }) => {
  const [at, setAt] = useKeptState(`place ${page.ref}`, 0);  // its menu closes the panel
  const asked = useRef("");  // the place that was asked about in this visit
  const app = view.search.found?.items.find(item => item.ref === page.ref);
  const here = state.installed.find(known => known.installed && app?.places.some(p => p.key === known.key));
  const place = app?.places[at], running = !!state.job;
  const id = place ? `${place.key} ${place.source}` : "";
  useEffect(() => {
    if (!place || here || running || asked.current === id) return;
    asked.current = id;
    void store.lookAt(place);
  }, [id, running, !here]);
  if (here) return <AppPage store={store} view={view} state={state} page={{ key: here.key, name: appName(here) }} />;
  if (!app || !place) return <PanelSection>{infoRow("Not known any more", "Go back and search again.")}</PanelSection>;
  const offer = view.offer?.key === place.key && view.offer.source === place.source ? view.offer : null;
  const failed = state.results.find(r => r.key === place.key && !r.ok), refused = view.refused.offer;
  const again = () => void store.lookAt(place);
  // if it is not installed after all, what it asks for is read again: that may be the reason
  const install = (shown: Offer) => {
    asked.current = "";
    void store.install(shown);
  };
  return <PanelSection>
    {infoRow([app.name, app.version].filter(Boolean).join(" "), app.description)}
    {app.places.length > 1 && !running && <PanelSectionRow>
      <Select layout="below" label="Install for" selectedOption={at} onChange={option => setAt(option.data)}
        rgOptions={app.places.map((p, data) => ({ data, label: `${p.scope === "system" ? "Everyone (system)" : "Only you (user)"} · ${p.source}` }))} />
    </PanelSectionRow>}
    {running ? <JobRow store={store} view={view} state={state} /> : <>
      {failed && infoRow(warn(trouble(failed)), failed.error)}
      {refused && infoRow(warn("Could not complete"), refused)}
      {offer && <>
        {infoRow("What it may use", offer.permissions.join(", ") || "Nothing outside its sandbox")}
        {infoRow("Download", upTo(offer.size))}
        {infoRow("Source", `${offer.source} · ${app.ref.split("/")[1]}`)}
      </>}
      <PanelSectionRow>
        {offer ? <ActionButton disabled={!!view.starting} onClick={() => install(offer)}>{view.starting === "offer" ? "Starting…" : "Install"}</ActionButton>
          : <ActionButton disabled={!refused} onClick={again}>{refused ? "Try again" : "Reading what it needs…"}</ActionButton>}
      </PanelSectionRow>
    </>}
  </PanelSection>;
};

const AddonsPage: FC<Props> = ({ store, view, state }) => <>
  <PanelSection>
    {infoRow("What these are", "Parts that apps share, such as graphics drivers and translations.")}
    {state.job?.kind === "update" || finishing(state) ? <JobRow store={store} view={view} state={state} />
      : !!state.addons.length && <PanelSectionRow>
        <ActionButton disabled={!!state.job || !!view.starting} description={view.refused.update && described("", view.refused.update)}
          onClick={() => void store.update(state.addons.map(group => group.key), null)}>{view.starting === "update" ? "Starting…" : "Update add-ons"}</ActionButton>
      </PanelSectionRow>}
    {!state.job && state.results.filter(r => !r.ok && r.key.endsWith(":addons")).map(r =>
      <div key={r.key}>{infoRow(warn(`Not updated: ${r.name}`), r.error)}</div>)}
    {!state.addons.length && (state.error || state.problems.length
      ? infoRow(warn("Not known"), "Not everything was checked. The main page says why.")
      : infoRow(state.unreachable.some(item => item.key.includes(":runtime/")) ? "Nothing else to update" : "Up to date"))}
  </PanelSection>
  {state.addons.map(group => <PanelSection key={group.key}
    title={state.addons.length > 1 ? group.scope === "system" ? "System installation" : "User installation" : undefined}>
    {group.items.map(item => <div key={item.ref}>{infoRow(item.name, [change(item), upTo(item.size)].filter(Boolean).join(" · "))}</div>)}
  </PanelSection>)}
</>;

const SettingsPage: FC<Props & { left: string; open(page: Page): void }> = ({ store, view, state, left, open }) => {
  const visible = useQuickAccessVisible();
  const { interval, notify: tell, auto } = state.settings;
  const skipped = state.installed.filter(app => app.skipped);
  return <PanelSection>
    <PanelSectionRow>
      <Select key={view.refused.interval ?? ""} layout="below" label="Check in the background" rgOptions={INTERVALS} selectedOption={interval}
        description={described("Waits while a game runs or there is no network.", view.refused.interval)}
        onChange={option => void store.setOption("interval", option.data)} />
    </PanelSectionRow>
    <PanelSectionRow>
      <Switch label="Notifications" checked={tell && !!interval} disabled={!interval} onChange={on => store.setOption("notify", on)}
        description={described("One message when there is something new.", view.refused.notify)} />
    </PanelSectionRow>
    <PanelSectionRow>
      <Switch label="Automatic updates" checked={auto && !!interval} disabled={!interval} onChange={on => store.setOption("auto", on)}
        description={described(interval ? "Never during a game. Apps that are open wait, and new permissions need your OK."
          : "Needs checks in the background.", view.refused.auto)} />
    </PanelSectionRow>
    <SectionLink title="Skipped apps" focus={left === "skipped" && visible} onOpen={() => open({ at: "skipped" })}
      description={skipped.length ? names(skipped.map(appName)) : "None"} />
  </PanelSection>;
};

const SkippedPage: FC<Props> = ({ store, view, state }) => <PanelSection>
  {infoRow("Apps to skip", "Left out of Update all, automatic updates, and notifications. Discover still offers their updates.")}
  {!state.installed.length && infoRow("No Flatpak apps found", "Check for updates on the main page first.")}
  {state.installed.map(app => <PanelSectionRow key={app.key}>
    <Switch label={appName(app)} checked={app.skipped} onChange={on => store.setSkipped(app.key, on)}
      description={described(app.installed ? undefined : "Not installed any more.", view.refused[app.key])} />
  </PanelSectionRow>)}
</PanelSection>;

const UnusedPage: FC<Props> = ({ store, view, state }) => {
  const looked = useRef(false);  // once in each visit, after what runs now; a removal looks again by itself
  const running = state.job?.kind;
  useEffect(() => {
    if (store.removing || running === "unused" || running === "remove") looked.current = true;
    if (running || looked.current) return;
    looked.current = true;
    void store.findUnused();
  }, [running]);
  const unused = state.unused ?? [], refused = view.refused.unused, bytes = total(unused);
  const remove = () => confirmAction(`Remove ${unused.length === 1 ? "this add-on" : `these ${unused.length} add-ons`}?`,
    "No installed app uses them. Your apps and their data stay. Flatpak downloads them again when an app needs them.",
    "Remove", async () => {
      const answer = await store.removeUnused(unused);
      if (answer.ok) notify(NAME, `Removed ${answer.removed} unused ${answer.removed === 1 ? "add-on" : "add-ons"} (${size(answer.freed ?? 0)}).`);
    }, { destructive: true });
  if (state.job) return <PanelSection><JobRow store={store} view={view} state={state} /></PanelSection>;
  return <PanelSection>
    {refused && infoRow(warn("Could not complete"), refused)}
    {state.unused && (unused.length
      ? infoRow(`${unused.length} unused · about ${size(bytes)}`, "Left over from apps and versions that are gone.")
      : infoRow("Nothing to remove", "Every add-on is used by an app."))}
    {unused.map(u => <div key={`${u.scope}:${u.id}/${u.branch}`}>{infoRow(u.name, [u.branch, u.size ? size(u.size) : ""].filter(Boolean).join(" · "))}</div>)}
    <PanelSectionRow>
      {unused.length ? <ActionButton onClick={remove}>Remove</ActionButton>
        : <ActionButton onClick={() => void store.findUnused()}>Look again</ActionButton>}
    </PanelSectionRow>
  </PanelSection>;
};

const TITLES = { apps: "Installed apps", search: "Install an app", addons: "Add-ons", settings: "Settings", skipped: "Skipped apps", unused: "Unused add-ons", about: "About" };

const Panel: FC<{ store: Store; updates: UpdateController }> = ({ store, updates }) => {
  const [view, setView] = useState(store.get());
  const [page, setPage] = useKeptState<Page>("page", { at: "main" });
  const [left, setLeft] = useState("");  // the page just closed: its row takes the D-pad back
  const visible = useQuickAccessVisible();
  useEffect(() => {
    const off = store.subscribe(() => setView(store.get()));
    void store.open();
    return off;
  }, [store]);
  useEffect(() => {
    store.visible = visible;
    store.showsResults = visible && page.at === "main";
    return () => { store.visible = store.showsResults = false; };
  }, [store, visible, page.at]);
  const { state, error } = view;
  if (!state) return <>
    {statusPlaceholder({ label: `${NAME} unavailable`, error: error || null, onRetry: () => void store.open() })}
    {error && <UpdateSection controller={updates} version={__PLUGIN_VERSION__} />}
  </>;
  const props = { store, view, state };
  if (page.at === "main") return <>
    <UpdateBanner controller={updates} onOpen={() => setPage({ at: "about" })} />
    {error && <PanelSection>{infoRow(warn("The panel could not be refreshed"), error)}</PanelSection>}
    <Main {...props} left={left} open={setPage} />
  </>;
  const parent = page.at === "skipped" ? "settings" : page.at === "offer" ? "search" : page.at === "app" ? page.from : "main";
  const nested = { left, open: (next: Page) => { setLeft(""); setPage(next); } };
  const close = () => {
    // a result is one row for all installations
    setLeft(page.at === "app" ? page.from === "search" ? page.key.slice(page.key.indexOf(":") + 1) : page.key : page.at === "offer" ? page.ref : page.at);
    setPage({ at: parent });
  };
  // a row of this page takes the D-pad back, if it is still there
  const returned = page.at === "settings" ? left === "skipped" : page.at === "apps" ? state.installed.some(app => app.installed && app.key === left)
    : page.at === "search" && !!view.search.found?.items.some(item => item.ref === left);
  return <PageShell key={page.at} onBack={close}>
    <PageHeader title={page.at === "app" || page.at === "offer" ? page.name : TITLES[page.at]}
      back={parent === "main" ? NAME : TITLES[parent]} onBack={close} focus={visible && !returned} />
    {page.at === "apps" && <AppsPage {...props} {...nested} />}
    {page.at === "search" && <SearchPage {...props} {...nested} />}
    {page.at === "offer" && <OfferPage {...props} page={page} />}
    {page.at === "app" && <AppPage {...props} page={page} />}
    {page.at === "addons" && <AddonsPage {...props} />}
    {page.at === "settings" && <SettingsPage {...props} {...nested} />}
    {page.at === "skipped" && <SkippedPage {...props} />}
    {page.at === "unused" && <UnusedPage {...props} />}
    {page.at === "about" && <AboutPage name={NAME} version={state.version} license="GPL-3.0-or-later"
      source="github.com/Rayekkk/DeckyFlatpaks" description="Updates, installs and removes Flatpak apps without leaving Gaming Mode."
      notes="Copyright (c) 2026 Rayek. Not affiliated with or endorsed by Valve or Flatpak." updates={updates} home={state.home} />}
  </PageShell>;
};

type Running = { draw(): ReactNode; redraws: Set<() => void> };
const shared = window as unknown as { deckyFlatpaksPanel?: Running };

/** Draws the panel of the copy of the plugin that runs now. After an update Decky goes on showing the content of the old
 *  copy when its page was the last one open, and that one hears nothing any more. */
const Content: FC = () => {
  const [, redraw] = useState({});
  useEffect(() => {
    const again = () => redraw({}), redraws = shared.deckyFlatpaksPanel?.redraws;
    redraws?.add(again);
    return () => { redraws?.delete(again); };
  }, []);
  return shared.deckyFlatpaksPanel?.draw();
};

export default definePlugin(() => {
  const store = new Store();
  store.start();
  // belongs to the plugin, not the panel: closing the menu keeps a check or a download going
  const updates = new UpdateController({ channels: true, check: checkUpdates, download: downloadUpdate }, "deckyflatpaks");
  updates.watch();
  const redraws = shared.deckyFlatpaksPanel?.redraws ?? new Set();
  shared.deckyFlatpaksPanel = { draw: () => <Panel store={store} updates={updates} />, redraws };
  redraws.forEach(redraw => redraw());
  return {
    name: NAME,
    titleView: <div className={staticClasses.Title}>{NAME}</div>,
    content: <Content />,
    icon: <Icon>{BoxIcon}</Icon>,
    onDismount: () => {
      updates.dispose();
      store.stop();
    },
  };
});
