// 设置「显示哪些」接进桌宠页面：Gemini（Antigravity）额度按模式显示，换模式立刻重画。
// 跑 app/web/index.html 整段真实脚本，DOM 和时钟是假的；不开窗口、不联网。
//   node tests/quota_mode_page_test.cjs
'use strict'
const { makePage, WEB } = require('./page_harness.cjs')
const path = require('path')

const POSES = ['idle', 'thinking', 'listening', 'happy', 'tired']
const manifest = { characters: Object.fromEntries(['claude', 'gemini'].map(id =>
  [id, { name: id, greeting: id + ' hello', lines: {}, poses: Object.fromEntries(POSES.map(p => [p, [`/characters/${id}/${p}.webp`]])) }])) }
const sample = now => ({ bars: [
  { label: 'Gemini 5小时', left: 0.89, reset: now + 3600, group: 'Gemini' },
  { label: 'Gemini 本周', left: 0.95, reset: now + 3 * 86400, group: 'Gemini' },
  { label: 'Claude/GPT 5小时', left: 1, group: 'Claude/GPT' },
  { label: 'Claude/GPT 本周', left: 1, group: 'Claude/GPT' },
] })
async function fresh() {
  const e = makePage()
  e.run(`init(${JSON.stringify(manifest)})`)
  await e.advance(1000)
  e.run(`setCharacter('gemini'); setQuotaStyle('text')`)
  await e.advance(1000)
  return e
}
const feed = e => e.run(`setQuota('gemini', ${JSON.stringify(sample(0))}.bars ? (q => (q.bars.forEach(b => b.reset && (b.reset += Date.now() / 1000)), q))(${JSON.stringify(sample(0))}) : null)`)
const lines = e => e.run(`$('quota').children.map(c => c.textContent)`)
function assert(c, msg) { if (!c) throw Error(msg) }

const cases = [
  ['agy_mode_default_week', async () => {
    const e = await fresh(); feed(e)
    const l = lines(e)
    assert(l.length === 2 && l[0].startsWith('5小时 剩余 89%') && l[1].startsWith('本周 剩余 95%'), `week: ${JSON.stringify(l)}`)
  }],
  ['agy_mode_cg_switches_back', async () => {
    const e = await fresh(); feed(e)
    e.run(`setAgyQuotaMode('cg')`)
    const l = lines(e)
    assert(l.length === 2 && l[0].startsWith('Gemini 5小时') && l[1].startsWith('Claude/GPT'), `cg: ${JSON.stringify(l)}`)
    e.run(`setAgyQuotaMode('week')`)
    assert(lines(e)[0].startsWith('5小时 剩余'), `back to week: ${JSON.stringify(lines(e))}`)
  }],
  ['agy_mode_before_quota', async () => {
    const e = await fresh()
    e.run(`setAgyQuotaMode('cg')`); feed(e)
    assert(lines(e)[1]?.startsWith('Claude/GPT'), `cg first: ${JSON.stringify(lines(e))}`)
  }],
  ['agy_mode_null_quota', async () => {
    const e = await fresh()
    e.run(`setQuota('gemini', null)`)
    e.run(`setAgyQuotaMode('cg'); setAgyQuotaMode('week')`)
    assert(lines(e).length === 0, `null: ${JSON.stringify(lines(e))}`)
  }],
  // Antigravity 关了：外壳接着交最后一次的数（source: stale），两种模式都标「HH:mm 的数据」
  ['agy_stale_keeps_last_with_time', async () => {
    const e = await fresh()
    e.run(`setQuota('gemini', Object.assign(${JSON.stringify(sample(0))}, { source: 'stale', at: Date.now() / 1000 - 600 }))`)
    const l = lines(e)
    assert(l.length === 2 && /· \d\d:\d\d 的数据$/.test(l[1]), `week stale: ${JSON.stringify(l)}`)
    e.run(`setAgyQuotaMode('cg')`)
    assert(/· \d\d:\d\d 的数据$/.test(lines(e).at(-1)), `cg stale: ${JSON.stringify(lines(e))}`)
  }],
  ['agy_mode_bars_style', async () => {
    const e = await fresh(); e.run(`$('foot').offsetHeight = 40; setQuotaStyle('bars')`); feed(e)   // 假 DOM 没有排版：告诉它底栏放得下，不然退回文字
    const labels = e.run(`$('quota').children.map(r => r.children[0]?.textContent)`)
    assert(JSON.stringify(labels) === JSON.stringify(['5小时', '本周']), `bars: ${JSON.stringify(labels)}`)
  }],
  ['claude_bars_only_formatted_in_web', async () => {
    const e = await fresh()
    e.run(`setCharacter('claude'); setQuotaStyle('text')`)
    await e.advance(1000)
    // 即使外部夹带了旧 text，只要带 bars 前端也完全忽略外部 text、用 bars 自己拼
    e.run(`setQuota('claude', { text: '外部旧文案 剩余 99%', low: false, bars: [{ label: '5小时', left: 0.08, reset: Date.now() / 1000 + 3600 }, { label: '本周', left: 0.6 }] })`)
    const l = lines(e)
    assert(l.length === 2 && /^5小时 剩余 8% · \d\d:\d\d 重置$/.test(l[0]) && l[1] === '本周 剩余 60%', `claude text: ${JSON.stringify(l)}`)
    assert(e.run(`$('quota').classList.contains('low')`) === true, 'claude low')
  }],
  ['deepseek_lines_array_renders_multi_currency', async () => {
    const e = await fresh()
    e.run(`setCharacter('claude'); setQuotaStyle('text')`)
    await e.advance(1000)
    e.run(`setQuota('claude', { lines: ['余额 ¥10.00', '$4.97'], low: false })`)
    const l = lines(e)
    assert(JSON.stringify(l) === JSON.stringify(['余额 ¥10.00', '$4.97']), `lines: ${JSON.stringify(l)}`)
  }],
]

;(async () => {
  const failures = []
  for (const [name, fn] of cases) {
    try { await fn() } catch (err) { failures.push({ name, error: err.message }) }
  }
  console.log(JSON.stringify({ file: path.join(WEB, 'index.html'), passed: cases.length - failures.length, failed: failures.length, failures }, null, 2))
  if (failures.length) process.exitCode = 1
})()
