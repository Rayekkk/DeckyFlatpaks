// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// The panel's copy of the backend's state. It belongs to the plugin, not the panel, so notifications also come while the
// panel is closed. Everything lasting is in the backend: a panel that opens anew only reads it again.
import { addEventListener, callable, removeEventListener } from "@decky/api";
import { errorText, Result, settle } from "@rayek/deckykit/frontend/result";
import { notify } from "@rayek/deckykit/frontend/ui";
import { removeShortcuts } from "./steam";
import { noticeText } from "./text";

export const NAME = "Decky Flatpaks";

type Scope = "system" | "user";
export type Item = { name: string; version: string; new_version: string; size: number };
export type App = Item & { key: string; scope: Scope; both: boolean; permissions: string[]; replaced: string;
  held: boolean; skipped: boolean };
type Addons = { key: string; scope: Scope; items: Array<Item & { ref: string }> };
type Known = { key: string; name: string; scope: Scope | null; both: boolean; skipped: boolean; installed: boolean;
  version: string; size: number };
/** What a run did with its apps. */
export type What = "update" | "install" | "uninstall";
export type Job = { kind: "check" | "unused" | "remove" | "look" | What; key: string; name: string; index: number; total: number;
  percent: number | null; stopping: boolean };
/** `partial`: not `ok` only because of an add-on; the app itself is updated or installed. */
export type Done = { kind: What; key: string; name: string; ok: boolean; partial: boolean; error: string; restart: boolean };
export type Unused = { scope: Scope; id: string; branch: string; name: string; size: number };
/** An app that can be installed, and where to and from: `key` is the one it has once it is installed there. */
export type Place = { key: string; scope: Scope; source: string };
export type Listed = { ref: string; name: string; description: string; version: string; size: number; places: Place[] };
type Found = { items: Listed[]; more: number; problem: string };
/** What installing an app downloads and allows. */
export type Offer = { key: string; source: string; permissions: string[]; size: number };
export type State = {
  version: string; home: string;
  settings: { interval: number; notify: boolean; auto: boolean };
  apps: App[]; addons: Addons[]; installed: Known[];
  /** Names of the add-ons Flatpak was told to hold back. */
  held_addons: string[];
  /** Apps and add-ons that come from no working source, so nobody can say whether they have an update. */
  unreachable: Array<{ key: string; name: string; source: string }>;
  /** What the last check could not reach, and why it failed altogether. */
  problems: string[]; error: string;
  /** Seconds since 1970, by the backend's clock. */
  checked_at: number; tried_at: number; now: number;
  job: Job | null; results: Done[]; unused: Unused[] | null;
};
export type Notice =
  | { kind: "available"; apps: string[]; addons: number }
  | { kind: "finished"; what: What; auto: boolean; keys: string[]; done: string[]; partial: string[]; failed: string[]; restart: string[] };

type Answer = Result<State> & { removed?: number; freed?: number; found?: Found; offer?: Offer };

const getState = callable<[], Answer>("get_state");
const check = callable<[soft: boolean], Answer>("check");
/** Key of an app: the new permissions that were on the screen when the user agreed. */
export type Accepted = Record<string, string[]>;
const update = callable<[keys: string[], accepted: Accepted | null], Answer>("update");
const stopQueue = callable<[], Answer>("stop_queue");
const setOption = callable<[name: string, value: number | boolean], Answer>("set_option");
const setSkipped = callable<[key: string, on: boolean], Answer>("set_skipped");
const search = callable<[text: string], Answer>("search");
const lookAt = callable<[key: string, source: string], Answer>("look_at");
const install = callable<[key: string, source: string, accepted: string[]], Answer>("install");
const uninstall = callable<[key: string], Answer>("uninstall");
const findUnused = callable<[], Answer>("find_unused");
const removeUnused = callable<[keys: string[]], Answer>("remove_unused");
const takeNotices = callable<[], Result<Notice[]>>("take_notices");

export type View = {
  state: State | null;
  /** Why the state could not be read. */
  error: string;
  /** Control: why its last change was refused. */
  refused: Record<string, string>;
  /** The last search, kept while its results are opened one after another. */
  search: { text: string; busy: boolean; found: Found | null };
  offer: Offer | null;
  /** The control of an update, installation or removal that was asked for and is not answered yet. */
  starting: string;
};

export class Store {
  private view: View = { state: null, error: "", refused: {}, search: { text: "", busy: false, found: null }, offer: null, starting: "" };
  private listeners = new Set<() => void>();
  private asked = 0;
  private shown = 0;
  private closed = false;
  /** The panel is on the screen: what it shows needs no toast. */
  visible = false;
  /** So is the page with the results of an update. */
  showsResults = false;
  /** The removal of unused add-ons was asked for and is not answered yet. */
  removing = false;

  get = () => this.view;
  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };
  private publish(next: Partial<View>) {
    if (this.closed) return;
    this.view = { ...this.view, ...next };
    this.listeners.forEach(listener => listener());
  }

  private onChanged = () => void this.refresh();
  private onProgress = (job: Job) => {
    if (this.view.state) this.publish({ state: { ...this.view.state, job } });
  };
  private onNotice = () => void this.tell();

  start() {
    addEventListener("changed", this.onChanged);
    addEventListener("progress", this.onProgress);
    addEventListener("notice", this.onNotice);
    void this.tell();  // the backend may have been first
  }
  stop() {
    this.closed = true;
    removeEventListener("changed", this.onChanged);
    removeEventListener("progress", this.onProgress);
    removeEventListener("notice", this.onNotice);
    this.listeners.clear();
  }

  private async tell() {
    const answer = await settle(takeNotices());
    if (this.closed) return;
    for (const notice of answer.state ?? []) {
      // a shortcut to nothing would stay in the library; Steam's trouble with it is no reason to be silent
      if (notice.kind === "finished" && notice.what === "uninstall") notice.keys.forEach(key => void removeShortcuts(key).catch(console.warn));
      if (notice.kind === "finished" ? this.showsResults && !notice.auto : this.visible) continue;
      notify(NAME, noticeText(notice));
    }
  }

  /** The answer of a call; an older one that comes late does not replace a newer one. */
  private async take(call: Promise<Answer>): Promise<Answer> {
    const turn = ++this.asked;
    const answer = await settle(call);
    if (answer.state && turn > this.shown) {
      this.shown = turn;
      this.publish({ state: answer.state, error: "" });
    }
    return answer;
  }

  async refresh() {
    const answer = await this.take(getState());
    if (!answer.state) this.publish({ error: errorText(answer.error, "The backend gave no reason.") });
  }

  /** `control`: where a refusal is shown until the next try. */
  private async ask(control: string, call: Promise<Answer>): Promise<Answer> {
    const { [control]: _old, ...refused } = this.view.refused;
    this.publish({ refused });
    const answer = await this.take(call);
    if (!answer.ok) {
      const error = errorText(answer.error, "The backend gave no reason.");
      this.publish({ refused: { ...this.view.refused, [control]: error } });
      notify(NAME, error);
    }
    return answer;
  }

  /** Shown at once, also when a busy console takes a moment to answer. */
  private async begin(control: string, call: Promise<Answer>) {
    this.publish({ starting: control });
    await this.ask(control, call);
    this.publish({ starting: "" });
  }

  /** The panel was opened: a check of its own only when the last one is old. */
  async open() {
    await this.refresh();
    if (this.view.state) await this.take(check(true));
  }
  check = () => this.ask("check", check(false));
  update = (keys: string[], accepted: Accepted | null) => this.begin("update", update(keys, accepted));
  stopQueue = () => this.ask("update", stopQueue());
  setOption = (name: string, value: number | boolean) => this.ask(name, setOption(name, value));
  setSkipped = (key: string, on: boolean) => this.ask(key, setSkipped(key, on));
  type = (text: string) => this.publish({ search: { ...this.view.search, text } });
  search = async () => {
    const { text, busy } = this.view.search;
    if (busy) return;
    this.publish({ search: { text, busy: true, found: null } });
    const answer = await this.ask("search", search(text));
    this.publish({ search: { ...this.view.search, busy: false, found: answer.found ?? null } });
  };
  /** Of another place the old answer says nothing. */
  lookAt = async (place: Place) => {
    this.publish({ offer: null });
    const answer = await this.ask("offer", lookAt(place.key, place.source));
    if (answer.offer) this.publish({ offer: answer.offer });
  };
  install = (offer: Offer) => this.begin("offer", install(offer.key, offer.source, offer.permissions));
  uninstall = (key: string) => this.begin("uninstall", uninstall(key));
  findUnused = () => this.ask("unused", findUnused());
  removeUnused = (unused: Unused[]) => {
    this.removing = true;
    return this.ask("unused", removeUnused(unused.map(u => `${u.scope}:${u.id}/${u.branch}`))).finally(() => { this.removing = false; });
  };
}
