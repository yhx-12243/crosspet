// Antigravity 的 Gemini 额度按设置「显示哪些」挑（设计见 docs/superpowers/specs/2026-11-24-gemini-额度显示模式-design.md，测试 tests/agy_quota.test.js）。
// 外壳交来 { text, low, bars }：text 每组挑一行（Gemini、Claude/GPT），bars 是每组每个窗口一项、带 group。
// - week（默认）：只看 Gemini 组的各个窗口，排得和 GPT / Claude 的额度一样：「5小时 剩余 89% · 15:35 重置 ｜ 本周 剩余 95%」
//   （文字格式同 codex-quota.js：只在剩得最少的那个后面标重置时间；过了重置时间的算满）
// - cg：原样，就是外壳挑的两组各一行
// 两种都会在旧数据后面标「HH:mm 的数据」（见 view）
;(function (root) {
  const pad = n => String(n).padStart(2, '0')
  function when(sec, nowSec) {
    const d = new Date(sec * 1000)
    return sec - nowSec < 86400 ? `${pad(d.getHours())}:${pad(d.getMinutes())}` : `${d.getMonth() + 1}/${d.getDate()}`
  }
  const past = (b, nowSec) => b.reset > 0 && b.reset <= nowSec
  const pct = b => Math.max(0, Math.min(100, Math.round((+b.left || 0) * 100)))
  const windowOf = (b, group) => (group && b.label.startsWith(group) ? b.label.slice(group.length) : b.label).trim()

  // 一个池只挑一个窗口（和 quota-aggregate.js 一致）：5小时没满就用 5小时；否则用最紧的；
  // 例外：最紧的 ≤10% 时不管 5小时怎样都用它；一样紧的取重置更晚的，都没重置时间时取非 5小时的长窗口
  function pickBar(list, group) {
    let tight = null
    for (const b of list) {
      const br = b.reset || 0, tr = tight ? (tight.reset || 0) : 0
      if (!tight || b.left < tight.left
          || (b.left === tight.left && (br > tr || (br === tr && windowOf(tight, group) === '5小时' && windowOf(b, group) !== '5小时')))) tight = b
    }
    const five = list.find(b => windowOf(b, group) === '5小时')
    return tight.left > 0.1 && five && five.left < 1 ? five : tight
  }

  // Antigravity 关了 / 问不到时外壳接着交最后一次的数（source: 'stale'，at 是几点问到的）：和 GPT 一样在后面标「HH:mm 的数据」
  function view(q, mode, nowSec) {
    const v = pick(q, mode, nowSec)
    if (!v || q.source !== 'stale' || !(q.at > 0)) return v
    const d = new Date(q.at * 1000), time = `${pad(d.getHours())}:${pad(d.getMinutes())}`, note = `${time} 的数据`
    return { ...v, text: `${v.text} · ${note}`, textAlt: `${v.text} (${time})`, note }
  }

  // 单池多窗口排版（Gemini week 模式、Claude mod）：只在剩得最少的窗口标重置时间，过了重置时间算满
  function formatWindows(bars, nowSec) {
    const live = bars.filter(b => !past(b, nowSec))
    const least = live.length ? Math.min(...live.map(pct)) : 100
    let marked = false
    const text = bars.map(b => {
      if (past(b, nowSec)) return `${b.label} 剩余 100%`
      let s = `${b.label} 剩余 ${pct(b)}%`
      if (!marked && pct(b) === least && b.reset > 0) { marked = true; s += ` · ${when(b.reset, nowSec)} 重置` }
      return s
    }).join(' ｜ ')
    return { text, low: least <= 10, bars }
  }

  // 多池按组挑窗口排版（Antigravity cg 模式、旧版 GetUserStatus 退路）：每组一行，有重置时间都标
  function formatGroups(bars, nowSec) {
    const groups = []
    for (const b of bars) {
      const g = b.group || ''
      let e = groups.find(x => x.g === g)
      if (!e) groups.push(e = { g, list: [] })
      e.list.push(b)
    }
    const rows = groups.map(e => {
      const eff = e.list.map(b => (past(b, nowSec) ? { ...b, left: 1, reset: 0 } : b))
      const b = pickBar(eff, e.g)
      const name = b.fullGroup || e.g || b.label
      const win = windowOf(b, e.g)
      const label = e.list.length > 1 && win ? `${name} ${win}` : name
      return { label, pct: pct(b), reset: b.reset > 0 ? b.reset : 0 }
    })
    const text = rows.map(r => `${r.label} 剩余 ${r.pct}%` + (r.reset > 0 ? ` · ${when(r.reset, nowSec)} 重置` : '')).join(' ｜ ')
    return { text, low: rows.some(r => r.pct <= 10), bars }
  }

  function pick(q, mode, nowSec) {
    if (!q || !Array.isArray(q.bars) || !q.bars.length) return null
    if (q.bars.every(b => !b.group)) return formatWindows(q.bars, nowSec)
    if (mode !== 'cg') {
      const own = q.bars.filter(b => b.group === 'Gemini')
      if (own.length && own.some(b => windowOf(b, 'Gemini'))) {
        const bars = own.map(b => ({ label: windowOf(b, 'Gemini') || b.label, left: b.left, ...(b.reset ? { reset: b.reset } : {}) }))
        return formatWindows(bars, nowSec)
      }
    }
    return formatGroups(q.bars, nowSec)
  }

  root.AgyQuota = { view, formatWindows }
  if (typeof module !== 'undefined') module.exports = { view, formatWindows }
})(typeof window !== 'undefined' ? window : globalThis)
