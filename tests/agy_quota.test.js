// Antigravity 的 Gemini 额度排版，按设置「显示哪些」挑（app/web/agy-quota.js）
const test = require('node:test')
const assert = require('node:assert/strict')
const { view } = require('../app/web/agy-quota.js')

const now = new Date(2027, 0, 15, 16).getTime() / 1000  // 固定在本地下午，往前两小时也在同一天
const sample = (over = {}) => ({
  bars: [
    { label: 'Gemini 5小时', left: 0.89, reset: now + 3600, group: 'Gemini', ...over.five },
    { label: 'Gemini 本周', left: 0.95, reset: now + 3 * 86400, group: 'Gemini', ...over.week },
    { label: 'Claude/GPT 5小时', left: 1, group: 'Claude/GPT', ...over.cgFive },
    { label: 'Claude/GPT 本周', left: 1, group: 'Claude/GPT', ...over.cgWeek },
  ],
})
const pad = n => String(n).padStart(2, '0')
const hm = sec => { const d = new Date(sec * 1000); return `${pad(d.getHours())}:${pad(d.getMinutes())}` }
const md = sec => { const d = new Date(sec * 1000); return `${d.getMonth() + 1}/${d.getDate()}` }

test('week_keeps_gemini_windows_like_gpt', () => {
  const v = view(sample(), 'week', now)
  assert.deepEqual(v.bars.map(b => b.label), ['5小时', '本周'])
  assert.deepEqual(v.bars.map(b => b.left), [0.89, 0.95])
  assert.deepEqual(v.items, [{ label: '5小时', pct: 89, time: hm(now + 3600) }, { label: '本周', pct: 95 }])
  assert.equal(v.low, false)
})
test('cg_formats_groups_from_bars_without_shell_text', () => {
  const q = sample({ cgWeek: { reset: now + 4 * 86400 } })
  const v = view(q, 'cg', now)
  assert.deepEqual(v.items, [
    { label: 'Gemini 5小时', pct: 89, time: hm(now + 3600) },
    { label: 'Claude/GPT 本周', pct: 100, time: md(now + 4 * 86400) },
  ])
  assert.equal(v.low, false)
  assert.equal(v.bars, q.bars)
})
test('cg_multi_pool_preserves_fullGroup_and_picks_tightest', () => {
  const q = {
    bars: [
      { label: 'Gemini 5小时', left: 1, reset: now + 3600, group: 'Gemini' },
      { label: 'Gemini 本周', left: 0.99, reset: now + 3 * 86400, group: 'Gemini' },
      { label: 'Argon 本周', left: 0.46, reset: now + 4 * 86400, group: 'Argon', fullGroup: 'Gemini 4 Argon' },
      { label: 'Claude/GPT 5小时', left: 1, reset: now + 3600, group: 'Claude/GPT' },
      { label: 'Claude/GPT 本周', left: 1, reset: now + 5 * 86400, group: 'Claude/GPT' },
    ],
  }
  const v = view(q, 'cg', now)
  assert.deepEqual(v.items, [
    { label: 'Gemini 本周', pct: 99, time: md(now + 3 * 86400) },
    { label: 'Gemini 4 Argon', pct: 46, time: md(now + 4 * 86400) },
    { label: 'Claude/GPT 本周', pct: 100, time: md(now + 5 * 86400) },
  ])
  assert.equal(v.low, false)
})
test('cg_weekly_low_not_hidden_by_5h', () => {
  const v = view(sample({ week: { left: 0.05 } }), 'cg', now)
  assert.deepEqual(v.items, [{ label: 'Gemini 本周', pct: 5, time: md(now + 3 * 86400) }, { label: 'Claude/GPT 本周', pct: 100 }])
  assert.equal(v.low, true)
})
test('legacy_bars_without_windows_show_all_groups_in_both_modes', () => {
  const q = {
    bars: [
      { label: 'Gemini', left: 0.52, reset: now + 3600, group: 'Gemini' },
      { label: 'Claude/GPT', left: 0.99, reset: now + 3600, group: 'Claude/GPT' },
    ],
  }
  const expected = [{ label: 'Gemini', pct: 52, time: hm(now + 3600) }, { label: 'Claude/GPT', pct: 99, time: hm(now + 3600) }]
  assert.deepEqual(view(q, 'week', now).items, expected)
  assert.deepEqual(view(q, 'cg', now).items, expected)
})
test('unknown_mode_is_week', () => assert.deepEqual(view(sample(), 'x', now), view(sample(), 'week', now)))
test('no_bars_returns_null_and_no_gemini_group_formats_from_bars', () => {
  assert.equal(view({ text: 'Gemini 剩余 50%', low: false }, 'week', now), null)
  assert.equal(view({ text: 'Gemini 剩余 50%', bars: [] }, 'cg', now), null)
  const b = { bars: [{ label: 'Claude/GPT 本周', left: 0.03, group: 'Claude/GPT' }] }
  assert.deepEqual(view(b, 'week', now), { items: [{ label: 'Claude/GPT', pct: 3 }], low: true, bars: b.bars })
})
test('null_passes_through', () => assert.equal(view(null, 'week', now), null))
test('weekly_tightest_gets_reset_mark_and_low', () => {
  const v = view(sample({ week: { left: 0.08 } }), 'week', now)
  assert.deepEqual(v.items, [{ label: '5小时', pct: 89 }, { label: '本周', pct: 8, time: md(now + 3 * 86400) }])
  assert.equal(v.low, true)
})
test('past_reset_window_counts_full', () => {
  const v = view(sample({ five: { left: 0.02, reset: now - 10 } }), 'week', now)
  assert.deepEqual(v.items, [{ label: '5小时', pct: 100 }, { label: '本周', pct: 95, time: md(now + 3 * 86400) }])
  assert.equal(v.low, false)
  const cg = view(sample({ five: { left: 0.02, reset: now - 10 } }), 'cg', now)
  assert.deepEqual(cg.items, [{ label: 'Gemini 本周', pct: 95, time: md(now + 3 * 86400) }, { label: 'Claude/GPT 本周', pct: 100 }])
  assert.equal(cg.low, false)
})
test('single_window', () => {
  const v = view({ bars: [{ label: 'Gemini 本周', left: 0.4, group: 'Gemini' }] }, 'week', now)
  assert.deepEqual(v.bars, [{ label: '本周', left: 0.4 }])
  assert.deepEqual(v.items, [{ label: '本周', pct: 40 }])
})

// Antigravity 关了：外壳接着交最后一次问到的数，带 source: 'stale' 和 at（几点问到的），和 GPT 一样标「HH:mm 的数据」
test('stale_marks_time_like_gpt', () => {
  const at = now - 1800
  const q = { ...sample(), source: 'stale', at }
  const w = view(q, 'week', now)
  assert.equal(w.note, `${hm(at)} 的数据`)
  assert.equal(w.items.at(-1).tail, `· ${hm(at)} 的数据`)
  assert.equal(w.items.at(-1).tailAlt, `(${hm(at)})`)
  const c = view(q, 'cg', now)
  assert.equal(c.note, `${hm(at)} 的数据`)
  assert.deepEqual(c.items, [
    { label: 'Gemini 5小时', pct: 89, time: hm(now + 3600) },
    { label: 'Claude/GPT 本周', pct: 100, tail: `· ${hm(at)} 的数据`, tailAlt: `(${hm(at)})` },
  ])
  assert.equal(c.bars, q.bars)
})
test('stale_past_reset_counts_full', () => {
  const v = view({ ...sample({ five: { left: 0.05, reset: now - 60 } }), source: 'stale', at: now - 7200 }, 'week', now)
  assert.deepEqual(v.items[0], { label: '5小时', pct: 100 })
  assert.equal(v.low, false)
})
test('live_has_no_note', () => assert.equal(view(sample(), 'week', now).note, undefined))
test('unread_says_so_in_both_modes', () => {
  for (const mode of ['week', 'cg']) assert.deepEqual(view({ unread: true }, mode, now), { text: '暂时读不到额度', low: false })
})

// 桌宠重启后先交上次存下的：可能是前几天的，只写时刻会看错
test('stale_from_another_day_shows_date', () => {
  const at = now - 2 * 86400
  assert.equal(view({ ...sample(), source: 'stale', at }, 'week', now).note, `${md(at)} 的数据`)
})
test('stale_cg_past_reset_rebuilds_items', () => {
  const q = { ...sample({ five: { left: 0.05, reset: now - 60 } }), text: 'Gemini 5小时 剩余 5% · 15:35 重置 ｜ Claude/GPT 5小时 剩余 100%', low: true, source: 'stale', at: now - 7200 }
  const v = view(q, 'cg', now)
  assert.deepEqual(v.items, [
    { label: 'Gemini 本周', pct: 95, time: md(now + 3 * 86400) },
    { label: 'Claude/GPT 本周', pct: 100, tail: `· ${hm(q.at)} 的数据`, tailAlt: `(${hm(q.at)})` },
  ])
  assert.equal(v.low, false)
  assert.equal(v.bars[0].left, 1)
})
test('stale_cg_weekly_low_still_wins', () => {
  const v = view({ ...sample({ five: { left: 0.5, reset: now - 60 }, week: { left: 0.02 } }), source: 'stale', at: now - 60 }, 'cg', now)
  assert.deepEqual(v.items[0], { label: 'Gemini 本周', pct: 2, time: md(now + 3 * 86400) })
  assert.equal(v.low, true)
})
