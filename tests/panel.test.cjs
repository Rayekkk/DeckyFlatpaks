// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// The real panel with a backend whose answers the test gives.
const test = require('node:test');
const assert = require('node:assert/strict');
const { harness, all, find, findText, settle } = require('./frontend_harness.cjs');

const NOW = 1_800_000_000;
const base = { version: '0.1.0', home: '/home/deck', settings: { interval: 24, notify: true, auto: false }, apps: [], addons: [],
  installed: [], held_addons: [], unreachable: [], problems: [], error: '', checked_at: NOW - 300, tried_at: NOW - 300, now: NOW, job: null, results: [], unused: null };
const app = (name, over = {}) => ({ key: `system:app/io.x.${name}/x86_64/stable`, scope: 'system', both: false,
  name, version: '1.0', new_version: '1.1', size: 5_000_000, permissions: [], replaced: '', held: false, skipped: false, ...over });
const known = (name, over = {}) => ({ key: app(name).key, name, scope: 'system', both: false, skipped: false, installed: true, ...over });
const addons = { key: 'system:addons', scope: 'system', items: [
  { ref: 'runtime/io.x.Mesa/x86_64/1', name: 'Mesa', version: '26.1', new_version: '', size: 200_000_000 }] };
const job = (over = {}) => ({ kind: 'update', key: app('One').key, name: 'One', index: 1, total: 3, percent: 40, stopping: false, ...over });
const ok = (over = {}, more = {}) => ({ ok: true, state: { ...base, ...over }, ...more });

/** The started plugin with its panel open; `state` answers every call, and a test may change it. */
async function open(state = {}, responses = {}) {
  const answers = { state };
  const names = ['get_state', 'check', 'update', 'stop_queue', 'set_option', 'set_skipped', 'find_unused'];
  const h = harness({ keep: ['Content'], ui: { showModal: node => { h.modal = node; return { Close() {} }; } }, responses: {
    ...Object.fromEntries(names.map(name => [name, () => ok(answers.state)])),
    remove_unused: () => ok(answers.state, { removed: 1, freed: 7_000_000 }), take_notices: { ok: true, state: [] },
    updates_check: { ok: true, status: 'current' }, ...responses } });
  const plugin = h.exports.default();
  const panel = () => h.render(plugin.content.props);
  await settle();
  panel();
  await settle();
  const sent = name => h.calls.filter(c => c.name === name).map(c => c.args);
  const press = async label => {
    const button = all(panel()).find(n => (n.type === 'ButtonItem' && [].concat(n.props.children).includes(label)));
    assert.ok(button, `button ${label}`);
    assert.ok(!button.props.disabled, `${label} is enabled`);
    button.props.onClick();
    await settle();
    return panel();
  };
  /** Opens the page behind a row. */
  const enter = label => {
    const row = all(panel()).find(n => n.type === 'Field' && n.props.onActivate && n.props.label === label);
    assert.ok(row, `row ${label}`);
    row.props.onActivate();
    return panel();
  };
  return { h, plugin, answers, panel, sent, press, enter, text: () => JSON.stringify(panel()) };
}

test('opening the panel reads the state and asks for a check only when the last one is old', async () => {
  const p = await open();
  assert.deepEqual(p.sent('check'), [[true]]);
  assert.ok(find(p.panel(), 'Field', 'Everything is up to date'));
  assert.ok(!p.text().includes('Update all'));
  await p.press('Check for updates');
  assert.deepEqual(p.sent('check'), [[true], [false]]);
});

test('a backend that does not answer leaves a way to update the plugin', async () => {
  const p = await open({}, { get_state: () => { throw new Error('gone'); } });
  assert.ok(findText(p.panel(), 'unavailable'));
  assert.ok(p.text().includes('Version') || p.text().includes('version'));
});

test('a panel that cannot be refreshed says so and keeps what it had', async () => {
  let gone = false;
  const p = await open({}, { get_state: () => { if (gone) throw new Error('gone'); return ok(); } });
  gone = true;
  p.h.emit('changed');
  await settle();
  const text = p.text();
  assert.ok(text.includes('The panel could not be refreshed') && text.includes('Everything is up to date') && !text.includes('Not up to date'));
});

test('no network is never shown as up to date', async () => {
  const p = await open({ error: 'No answer from flathub. Check the internet connection.', checked_at: NOW - 7200, apps: [app('One')] });
  const text = p.text();
  assert.ok(text.includes('Could not check for updates') && text.includes('No answer from flathub') && text.includes('2 h ago'));
  assert.ok(text.includes('Known before: 1 app update'));
  assert.ok(!text.includes('Everything is up to date'));
});

test('a source that did not answer is named', async () => {
  const p = await open({ problems: ['No answer from bad, so 1 item was not checked.'] });
  const text = p.text();
  assert.ok(text.includes('Not everything was checked') && text.includes('No answer from bad') && !text.includes('Everything is up to date'));
});

test('Update all takes apps and add-ons, without skipped, held and replaced ones', async () => {
  const apps = [app('One'), app('Two', { skipped: true }), app('Three', { held: true }), app('Four', { replaced: 'io.x.Five' })];
  const p = await open({ apps, addons: [addons] });
  assert.ok(find(p.panel(), 'Field', '1 app update · 1 add-on update'));
  await p.press('Update all');
  assert.deepEqual(p.sent('update'), [[[app('One').key, 'system:addons'], null]]);
});

test('new permissions are agreed to before the update', async () => {
  const p = await open({ apps: [app('One', { permissions: ['network', 'file access: home'] }), app('Two')] });
  await p.press('Update all');
  assert.deepEqual(p.sent('update'), []);
  const shown = JSON.stringify(p.h.modal);
  // a check meanwhile finds more: only what the window shows is agreed to
  p.answers.state = { apps: [app('One', { permissions: ['network', 'devices'] }), app('Two', { permissions: ['network'] })] };
  p.h.emit('changed');
  await settle();
  p.panel();
  assert.ok(shown.includes('Allow new permissions for One?') && shown.includes('file access: home') && shown.includes('Allow and update'));
  all(p.h.modal).find(n => n.props?.onOK).props.onOK();
  await settle();
  assert.deepEqual(p.sent('update'), [[[app('One').key, app('Two').key], { [app('One').key]: ['network', 'file access: home'] }]]);
});

test('an app page shows what it asks for and updates only that app', async () => {
  const p = await open({ apps: [app('One', { permissions: ['network'] })], installed: [known('One')] });
  p.enter('One');
  assert.ok(p.text().includes('1.0 → 1.1') && p.text().includes('Asks for new permissions'));
  await p.press('Allow and update');
  assert.deepEqual(p.sent('update'), [[[app('One').key], { [app('One').key]: ['network'] }]]);
  const toggle = find(p.panel(), 'ToggleField', 'Skip this app');
  void toggle.props.onChange(true);
  p.panel();
  await settle();
  assert.deepEqual(p.sent('set_skipped'), [[app('One').key, true]]);
});

test('a running update shows its progress and can stop after the item', async () => {
  const p = await open({ apps: [app('One'), app('Two')], job: job() });
  const bar = () => find(p.panel(), 'ProgressBar');
  assert.equal(find(p.panel(), 'Field', 'Updating One…').props.description, '1 of 3 · 40%');
  assert.ok(!p.text().includes('Update all'));
  p.h.emit('progress', job({ percent: 80 }));
  assert.equal(bar().props.nProgress, 80);
  await p.press('Stop after this one');
  assert.equal(p.sent('stop_queue').length, 1);
  p.answers.state = { results: [{ key: app('One').key, name: 'One', ok: true, partial: false, error: '', restart: true },
    { key: app('Two').key, name: 'Two', ok: false, partial: false, error: 'There is not enough free space.', restart: false }] };
  p.h.emit('changed');
  await settle();
  const text = p.text();
  assert.ok(text.includes('Not updated: Two') && text.includes('not enough free space') && text.includes('Restart One'));
});

test('a refused change says why at its control', async () => {
  const p = await open({ apps: [app('One')] }, { update: { ok: false, partial: false, error: 'Something else is still running.' } });
  await p.press('Update all');
  assert.ok(p.text().includes('Something else is still running.'));
  assert.equal(p.h.toasts.at(-1).body, 'Something else is still running.');
});

test('settings reach the backend, and automatic updates need background checks', async () => {
  const p = await open({ installed: [known('One', { skipped: true })] });
  p.enter('Settings');
  const auto = () => find(p.panel(), 'ToggleField', 'Automatic updates');
  assert.equal(auto().props.checked, false);
  void auto().props.onChange(true);
  p.panel();
  await settle();
  all(p.panel()).find(n => n.props?.rgOptions).props.onChange({ data: 0 });
  await settle();
  assert.deepEqual(p.sent('set_option'), [['auto', true], ['interval', 0]]);
  p.answers.state = { settings: { interval: 0, notify: true, auto: true } };
  p.h.emit('changed');
  await settle();
  assert.equal(auto().props.disabled, true);
  assert.equal(auto().props.checked, false);
});

test('unused add-ons are looked for, listed and removed after a question', async () => {
  const unused = [{ scope: 'system', id: 'io.x.Old', branch: '1', name: 'Old', size: 7_000_000 }];
  const p = await open({ unused });
  p.enter('Unused add-ons');
  await settle();
  assert.equal(p.sent('find_unused').length, 1);
  await p.press('Remove');
  assert.deepEqual(p.sent('remove_unused'), []);
  await all(p.h.modal).find(n => n.props?.onOK).props.onOK();
  await settle();
  assert.deepEqual(p.sent('remove_unused'), [[['system:io.x.Old/1']]]);
  assert.equal(p.h.toasts.at(-1).body, 'Removed 1 unused add-on (7.0 MB).');
});

test('a notice becomes one toast, also with the panel closed, and none for what is on the screen', async () => {
  const notice = { kind: 'available', apps: ['One', 'Two', 'Three', 'Four'], addons: 1 };
  const finished = { kind: 'finished', auto: true, done: ['One'], partial: [], failed: [], restart: [] };
  let waiting = [notice];
  const p = await open({}, { take_notices: () => { const state = waiting; waiting = []; return { ok: true, state }; } });
  assert.equal(p.h.toasts.length, 1);  // came before the panel was drawn
  assert.equal(p.h.toasts[0].body, 'Updates for One, Two, and 2 more, and 1 add-on update.');
  waiting = [{ ...finished, auto: false }, finished];
  p.h.emit('notice');
  await settle();
  assert.deepEqual(p.h.toasts.slice(1).map(t => t.body), ['Updated One.']);
  p.h.unmount();
  waiting = [notice];
  p.h.emit('notice');
  await settle();
  assert.equal(p.h.toasts.length, 3);
});

test('news found with the panel open bring no toast, also not later', async () => {
  let waiting = [];
  const p = await open({}, { take_notices: () => { const state = waiting; waiting = []; return { ok: true, state }; } });
  waiting = [{ kind: 'available', apps: ['One'], addons: 0 }];
  p.h.emit('notice');
  await settle();
  p.h.unmount();
  p.h.emit('notice');
  await settle();
  assert.equal(p.h.toasts.length, 0);
});

test('an unloaded plugin hears nothing', async () => {
  const p = await open();
  const before = p.h.calls.length;
  p.plugin.onDismount();
  for (const event of ['changed', 'progress', 'notice']) p.h.emit(event, job());
  await settle();
  assert.equal(p.h.calls.length, before);
});

test('the same app in both installations is told apart', async () => {
  const p = await open({ apps: [app('One', { both: true }), app('One', { both: true, scope: 'user', key: 'user:app/io.x.One/x86_64/stable' })] });
  assert.ok(p.text().includes('One (system)') && p.text().includes('One (user)'));
});

test('another build of the same version is not "1.0 → 1.0"', async () => {
  const p = await open({ apps: [app('One', { new_version: '' })] });
  assert.ok(p.text().includes('New build · up to 5.0 MB'));
});

test('a check leaves what is known on the screen', async () => {
  const p = await open({ apps: [app('One')], job: job({ kind: 'check', percent: null }) });
  assert.ok(p.text().includes('1 app update') && p.text().includes('Checked 5 min ago'));
  assert.equal(all(p.panel()).find(n => n.type === 'ButtonItem' && [].concat(n.props.children).includes('Update all')).props.disabled, true);
  await p.press('Checking for updates…');
  // nothing is known before the first one
  p.answers.state = { tried_at: 0, checked_at: 0, job: job({ kind: 'check' }) };
  p.h.emit('changed');
  await settle();
  assert.ok(find(p.panel(), 'ProgressBar') && !p.text().includes('Not checked yet'));
});

test('add-ons that were not updated say why on their page', async () => {
  const p = await open({ addons: [addons], results: [{ key: 'system:addons', name: 'Add-ons', ok: false, partial: false, error: 'No space.', restart: false }] });
  p.enter('Add-ons');
  assert.ok(p.text().includes('Not updated: Add-ons') && p.text().includes('No space.'));
});

test('an app page says "Up to date" only when that is known', async () => {
  const p = await open({ apps: [app('One')], installed: [known('One')] });
  p.enter('One');
  const now = async state => {
    p.answers.state = state;
    p.h.emit('changed');
    await settle();
    return p.text();
  };
  assert.ok((await now({ installed: [known('One')] })).includes('Up to date'));
  const failed = [{ key: app('One').key, name: 'One', ok: false, partial: false, error: 'It is not installed any more.', restart: false }];
  const gone = await now({ results: failed });
  assert.ok(gone.includes('Not installed any more') && !gone.includes('Up to date') && !gone.includes('Skip this app'));
  const unsure = await now({ installed: [known('One')], problems: ['One could not be checked.'] });
  assert.ok(unsure.includes('Not known') && !unsure.includes('Up to date'));
  assert.ok(!(await now({ installed: [known('One')], results: failed })).includes('Up to date'));
});

test('unused add-ons are looked for once the running check is over, and not during a removal', async () => {
  const p = await open({ job: job({ kind: 'check' }) });
  p.enter('Unused add-ons');
  await settle();
  assert.equal(p.sent('find_unused').length, 0);
  for (const state of [{}, { job: job({ kind: 'unused' }) }, { unused: [] }]) {
    p.answers.state = state;
    p.h.emit('changed');
    await settle();
    p.panel();
  }
  assert.equal(p.sent('find_unused').length, 1);
  const q = await open({ job: job({ kind: 'remove' }) });
  q.enter('Unused add-ons');
  q.answers.state = { unused: [] };
  q.h.emit('changed');
  await settle();
  q.panel();
  assert.equal(q.sent('find_unused').length, 0);
});

test('add-ons held back in Flatpak are named', async () => {
  const p = await open({ held_addons: ['Mesa'] });
  assert.ok(p.text().includes('Nothing else to update') && p.text().includes('Add-ons held back in Flatpak'));
});

test('what has no working source is named and never called up to date', async () => {
  const lost = (name, source = 'flathub') => ({ key: app(name).key, name, source });
  const p = await open({ unreachable: [lost('One')], installed: [known('One')], apps: [app('Two', { skipped: true })] });
  assert.equal(find(p.panel(), 'Field', 'Cannot be checked').props.description, 'One. No working source (flathub).');
  assert.ok(p.text().includes('Nothing else to update') && !p.text().includes('Everything is up to date'));
  // the page was opened while the app had an update
  p.answers.state = { apps: [app('One')], installed: [known('One')] };
  p.h.emit('changed');
  await settle();
  p.enter('One');
  p.answers.state = { unreachable: [lost('One'), lost('Two')], installed: [known('One')] };
  p.h.emit('changed');
  await settle();
  assert.ok(p.text().includes('Not known') && !p.text().includes('Up to date'));
  // every item is named, by its source; two branches of one add-on have one name
  const q = await open({ unreachable: [lost('A'), lost('B'), lost('X', 'beta'), lost('C'), lost('D'), lost('D'), lost('Old', '')] });
  const rows = all(q.panel()).filter(n => n.type === 'Field' && n.props.label === 'Cannot be checked').map(n => n.props.description);
  assert.deepEqual(rows, ['A, B, C, D. No working source (flathub).', 'X. No working source (beta).', 'Old. No working source.']);
});

test('add-ons without a working source are not called up to date', async () => {
  const p = await open({ addons: [addons] });
  p.enter('Add-ons');
  p.answers.state = { unreachable: [{ key: 'system:runtime/io.x.Codecs/x86_64/1', name: 'Codecs', source: 'flathub' }] };
  p.h.emit('changed');
  await settle();
  assert.ok(p.text().includes('Nothing else to update') && !p.text().includes('Up to date'));
});

test('an app that lacks only an add-on is not called "not updated"', async () => {
  let waiting = [];
  const results = [{ key: app('One').key, name: 'One', ok: false, partial: true, error: 'It is updated, but not all of its add-ons are.', restart: false }];
  const p = await open({ apps: [app('One')], installed: [known('One')] },
    { take_notices: () => { const state = waiting; waiting = []; return { ok: true, state }; } });
  p.enter('One');
  p.answers.state = { installed: [known('One')], results };
  p.h.emit('changed');
  await settle();
  const page = p.text();
  assert.ok(page.includes('Updated, but not all add-ons') && page.includes('It is updated, but') && !page.includes('Not updated'));
  waiting = [{ kind: 'finished', auto: false, done: [], partial: ['One'], failed: ['Two'], restart: [] }];
  p.h.emit('notice');
  await settle();
  assert.equal(p.h.toasts.at(-1).body, 'Not all add-ons of One were updated. Could not update Two.');
  const q = await open({ installed: [known('One')], results });
  assert.ok(q.text().includes('Updated, but not all add-ons: One') && !q.text().includes('Not updated'));
});

test('an open app that is updated in part has to be restarted too', async () => {
  const results = [{ key: app('One').key, name: 'One', ok: false, partial: true, error: 'It is updated, but not all of its add-ons are.', restart: true }];
  const p = await open({ apps: [app('One')], installed: [known('One')] });
  p.enter('One');
  p.answers.state = { installed: [known('One')], results };
  p.h.emit('changed');
  await settle();
  assert.ok(p.text().includes('Restart One'));
  const q = await open({ installed: [known('One')], results });
  assert.ok(q.text().includes('Restart One'));
});

test('the end of an update is told on a page that does not show it', async () => {
  let waiting = [];
  const p = await open({}, { take_notices: () => { const state = waiting; waiting = []; return { ok: true, state }; } });
  const end = async () => {
    waiting = [{ kind: 'finished', auto: false, done: ['One'], partial: [], failed: [], restart: [] }];
    p.h.emit('notice');
    await settle();
    return p.h.toasts.length;
  };
  assert.equal(await end(), 0);
  p.enter('Settings');
  assert.equal(await end(), 1);
});
