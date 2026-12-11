const test = require('node:test');
const assert = require('node:assert/strict');
const { quotaGroups, antigravityQuota, periodLabel } = require('../frontend/app/app.js');

const observed = new Date(2025, 0, 3, 12).getTime();
const hour = 3_600_000;
const active = (label, period, pct, delta) => ({
  target_label: label, period_kind: period, observed_at_ms: observed,
  state: { Active: { remaining_pct: pct, resets_in_ms: delta } },
});
const group = quotas => quotaGroups({ provider: 'antigravity', quotas });

test('each group keeps its own percentages and reset clocks', () => {
  const data = [
    active('Gemini', 'Weekly', 71.6, 4 * hour), active('Gemini', 'FiveHour', 40, hour),
    active('Other', 'Weekly', 28, 2 * hour),
  ];
  const groups = group(data);
  const now = observed + hour / 2;
  const [weekly, five] = groups.get('Gemini').map(q => antigravityQuota(q, observed, now));
  assert.equal(weekly.value, '剩余 72%');
  assert.match(weekly.detail, /3时30分后重置 \(16:00\)/);
  assert.equal(five.value, '剩余 40%');
  assert.match(five.detail, /30分钟后重置 \(13:00\)/);
  assert.equal(antigravityQuota(groups.get('Other')[0], observed, now).value, '剩余 28%');
  const missing = groups.get('Other')[1];
  assert.equal(missing.period_kind, 'FiveHour');
  assert.equal(antigravityQuota(missing, observed, now).value, '—');
  assert.deepEqual(group(data), groups); // Redrawing a snapshot does not add more rows.
});

test('zero is valid and an unknown balance may still have a reset time', () => {
  assert.equal(antigravityQuota(active('Gemini', 'Weekly', 0, hour), observed, observed).value, '剩余 0%');
  const q = { state: { UnknownBalance: { resets_at_ms: observed + hour } } };
  const missing = antigravityQuota(q, observed, observed);
  assert.equal(missing.value, '—');
  assert.match(missing.detail, /1小时后重置/);
  for (const invalid of [null, -1, 101, NaN, '0']) {
    assert.equal(antigravityQuota(active('Gemini', 'FiveHour', invalid, null), observed, observed).value, '—');
  }
});

test('a cached reading shows its own timestamp and never replenishes locally', () => {
  const q = active('Gemini', 'Weekly', 17, 2 * hour);
  const snapshotAt = observed + 3 * hour;
  const before = antigravityQuota(q, snapshotAt, snapshotAt + 2 * hour - 100, true);
  assert.equal(before.nextTick, 100);
  assert.match(before.detail, /缓存快照 · .*12:00/);
  assert.doesNotMatch(before.detail, /本地/);
  const end = antigravityQuota(q, snapshotAt, snapshotAt + 2 * hour, true);
  assert.equal(end.value, '上次剩余 17%');
  assert.match(end.detail, /等待新活动/);
  assert.equal(end.nextTick, Infinity);
});

test('model-only observations and offline token totals never gain quota periods', () => {
  const model = active('Single Model', { Unknown: null }, 61, hour);
  const usage = { target_label: '5h', period_kind: 'FiveHour', state: { TokenWindow: {} } };
  const groups = group([model, usage]);
  assert.deepEqual(groups.get('Single Model'), [model]);
  assert.equal(antigravityQuota(model, observed, observed).value, '剩余 61%');
  assert.deepEqual(groups.get(''), [usage]);
  assert.deepEqual([...group([])], []);
  const next = group([active('New group', 'FiveHour', 90, hour)]);
  assert.ok(!next.has('Single Model'));
});

test('Codex Pro continues to hide its 5h period', () => {
  const weekly = active('secondary', 'Weekly', 55, hour);
  const groups = quotaGroups({ provider: 'codex', credits: { plan_type: 'Pro Lite' },
    quotas: [weekly, active('primary', 'FiveHour', 0, hour)] });
  assert.deepEqual(groups.get(''), [weekly]);
});

test('a model named after a quota group keeps its own row and cannot fill a missing window', () => {
  const model = active('Gemini', { Unknown: null }, 61, hour);
  const weekly = active('Gemini', 'Weekly', 78, 2 * hour);
  const rows = group([model, weekly]).get('Gemini');
  assert.equal(rows.length, 3);
  assert.equal(antigravityQuota(rows.find(q => q === model), observed, observed).value, '剩余 61%');
  assert.equal(antigravityQuota(rows.find(q => q.period_kind === 'Weekly'), observed, observed).value, '剩余 78%');
  assert.equal(antigravityQuota(rows.find(q => q.period_kind === 'FiveHour'), observed, observed).value, '—');
});

test('periodLabel formats monthly, daily, hourly, and standard windows', () => {
  assert.equal(periodLabel({ target_label: 'Primary', period_kind: { Unknown: 43200 } }), '每月额度');
  assert.equal(periodLabel({ target_label: 'Primary', period_kind: { Unknown: 1440 } }), '每日额度');
  assert.equal(periodLabel({ target_label: 'Primary', period_kind: { Unknown: 120 } }), '2 小时额度');
  assert.equal(periodLabel({ target_label: 'Primary', period_kind: 'Weekly' }), '每周额度');
  assert.equal(periodLabel({ target_label: 'Primary', period_kind: 'FiveHour' }), '5 小时额度');
});
