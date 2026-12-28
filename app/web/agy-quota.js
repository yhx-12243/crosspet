// Antigravity 的 Gemini 额度按设置「显示哪些」挑（设计见 docs/superpowers/specs/2026-11-24-gemini-额度显示模式-design.md，测试 tests/agy_quota.test.js）。
// 外壳交来 bars，每组每个窗口一项、带 group。
// - week（默认）：只看 Gemini 组的各个窗口，排得和 GPT / Claude 的额度一样（5小时、本周两项，
//   只在剩得最少的那个后面标重置时间；过了重置时间的算满）
// - cg：每组按 pickBar 挑一行（Gemini、独立池、Claude/GPT），每行有重置时间都标上
// 两种都会在旧数据后面标「HH:mm 的数据」，不是今天的标「M/D 的数据」（见 view）
// 外壳交来 { unread: true }：Antigravity 开着，却一直读不到额度（多半是它更新后改了接口），也没有旧数据可用。说一声，免得以为是自己没设好
;(function (root) {
  const pad = n => String(n).padStart(2, '0')
  function when(sec, nowSec) {
    const d = new Date(sec * 1000)
    return sec - nowSec < 86400 ? `${pad(d.getHours())}:${pad(d.getMinutes())}` : `${d.getMonth() + 1}/${d.getDate()}`
  }
  // 合并显示也会直接读 bars，挑窗口前先把过了重置时间的算满。
  function refill(bars, nowSec) {
    const past = b => b.reset > 0 && b.reset <= nowSec
    return bars.some(past) ? bars.map(b => past(b) ? { ...b, left: 1, reset: 0 } : b) : bars
  }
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

  // Antigravity 关了 / 问不到时外壳接着交最后一次的数（source: 'stale'，at 是几点问到的）：和 GPT 一样在后面标「HH:mm 的数据」。
  // 桌宠重启后也会先交上次存下的（最多 7 天前的），所以可能不是今天的：只写时刻会看错，改写日期
  function view(q, mode, nowSec) {
    if (q?.unread) return { text: '暂时读不到额度', low: false }
    const v = pick(q, mode, nowSec)
    if (!v || q.source !== 'stale' || !(q.at > 0)) return v
    const d = new Date(q.at * 1000), today = d.toDateString() === new Date(nowSec * 1000).toDateString()
    const time = today ? `${pad(d.getHours())}:${pad(d.getMinutes())}` : `${d.getMonth() + 1}/${d.getDate()}`, note = `${time} 的数据`
    const items = v.items.map((it, i) => (i === v.items.length - 1 ? { ...it, tail: `· ${note}`, tailAlt: `(${time})` } : it))
    return { ...v, items, note }
  }

  // 单池多窗口结构化项（Gemini week 模式、Claude mod）：只在剩得最少的窗口标重置时间，过了重置时间算满
  function formatWindows(bars, nowSec) {
    bars = refill(bars, nowSec)
    const least = Math.min(100, ...bars.map(pct))
    let marked = false
    const items = bars.map(b => {
      const p = pct(b), item = { label: b.label, pct: p }
      if (!marked && p === least && b.reset > 0) { marked = true; item.time = when(b.reset, nowSec) }
      return item
    })
    return { items, low: least <= 10, bars }
  }

  // 多池按组挑窗口结构化项（Antigravity cg 模式、旧版 GetUserStatus 退路）：每组一行，有重置时间都标
  function formatGroups(bars, nowSec) {
    bars = refill(bars, nowSec)
    const groups = []
    for (const b of bars) {
      const g = b.group || ''
      let e = groups.find(x => x.g === g)
      if (!e) groups.push(e = { g, list: [] })
      e.list.push(b)
    }
    const items = groups.map(e => {
      const b = pickBar(e.list, e.g)
      const name = b.fullGroup || e.g || b.label
      const win = windowOf(b, e.g)
      const label = e.list.length > 1 && win ? `${name} ${win}` : name
      return { label, pct: pct(b), ...(b.reset > 0 ? { time: when(b.reset, nowSec) } : {}) }
    })
    return { items, low: items.some(r => r.pct <= 10), bars }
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
