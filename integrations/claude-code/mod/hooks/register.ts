import type { EngineInterface, Register } from 'claude-code'

// CrossPet × Claude Code（增强版 mod）
// 和标准钩子输出同一种状态（<状态目录>/claude-state.json，另按客户端写 claude@<客户端>-state.json），另外多两样：
// - 额度：session.measure 推来的 5 小时 / 每周窗口 → claude-quota.json
// - 被打断 / 出错：turn.complete 的 reason
// - 压缩上下文：session.compact
// - 等你回答：AskUserQuestion 提问、弹出授权框（Notification）
// 状态目录和桌宠、其他接入一致：CROSSPET_STATE_DIR > Windows 的 %LOCALAPPDATA%\CrossPet\state > macOS 的 /tmp/crosspet。

let home: string | undefined;
async function getHome($: EngineInterface): Promise<string> {
  return home ? home : (home = await $.env.get('HOME'))
}

async function relay($: EngineInterface, action: string, data: unknown): Promise<void> {
  const socketPath = `${await getHome($)}/.server/backend.sock`
  try {
    await $.http.fetch(`http://backend/crosspet/${action}`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json; charset=utf-8' },
      body: JSON.stringify(data),
      socketPath,
    })
  } catch {}
}

function dropSession($: EngineInterface, who: string, sid: string): Promise<void> {
  return relay($, 'session/drop', { who, sid })
}

function write($: EngineInterface, file: string, data: unknown): Promise<void> {
  return relay($, 'write', { file, data })
}

function writeLedger($: EngineInterface, ev: string, tool: string, sid: string, result: string, detail: string): Promise<void> {
  return relay($, 'ledger', { name: 'claude-mod', ev, tool, sid, result, detail })
}

function updateSession($: EngineInterface, who: string, sid: string, state: State, client: string): Promise<void> {
  return relay($, 'session/update', { who, sid, state, client })
}

const ID = 'claude'

// 走别家的兼容接口（DeepSeek / 智谱……）时换成对应的角色演，认不出的还是 Claude。
// 看的是模型名：每次请求前（turn.step）看这次要用的模型，回复回来再用 API 报的「实际作答的模型」校正，中途 /model 换了也跟得上。
// 不看环境变量：CC Switch 之类会把 ANTHROPIC_BASE_URL / ANTHROPIC_MODEL 写进 settings.json，
// 但 Claude 桌面 App 登录的账号照样走 Anthropic，只看环境变量会把它误认成 DeepSeek。
// 接口地址只在模型名完全认不出时参考
function characterForUrl(url: string): string | undefined {
  const u = url.toLowerCase()
  if (u.includes('deepseek.com')) return 'deepseek'
  if (u.includes('bigmodel.cn') || u.includes('z.ai') || u.includes('zhipu')) return 'glm'
  if (u.includes('moonshot') || u.includes('kimi')) return 'kimi'
  if (u.includes('x.ai')) return 'grok'
  return undefined
}
function characterForModel(model: string): string | undefined {
  const m = model.toLowerCase()
  if (/glm|zhipu|chatglm|z\.ai|zai-/.test(m)) return 'glm'
  // 和 crosspet-hook.py 的 character_for_model 同一个顺序
  if (/qwen|dashscope|bailian|tongyi/.test(m)) return 'qwen'
  if (/kimi|moonshot|k3/.test(m)) return 'kimi'
  if (m.includes('doubao')) return 'doubao'
  if (m.includes('grok')) return 'grok'
  if (m.includes('deepseek')) return 'deepseek'
  if (/claude|anthropic|opus|sonnet|haiku/.test(m)) return 'claude'
  if (m.includes('gemini')) return 'gemini'
  if (/^(gpt|o[1-9]|codex|chatgpt)/.test(m) || m.includes('openai')) return 'gpt'
  return undefined
}
// 会话 id → 正在演的角色（还没看到模型时是 Claude）
const actors = new Map<string, string>()
async function charactersDir($: EngineInterface): Promise<string> {
  return `${await getHome($)}/Library/Application Support/CrossPet/characters`
}
async function noteModel($: EngineInterface, model: string): Promise<void> {
  if (!model) return
  const sid = await $.session.id()
  let who = characterForModel(model) ?? characterForUrl((await $.env.get('ANTHROPIC_BASE_URL')) ?? '') ?? ID
  if (who !== ID && !(await $.fs.exists(`${await charactersDir($)}/${who}/character.json`))) who = ID   // 这个角色没装
  const old = actors.get(sid)
  if (old === who) return
  actors.set(sid, who)
  // 换了角色：这个会话从原来那个角色的多会话记录里拿掉，免得那边留着一张「还在忙」的卡片
  if (old) await dropSession($, old, sid)
  // 桌宠切到 Claude 的 App 时按它换角色（和 DeepSeek Harness、WorkBuddy 的 <宿主>-host.json 一样）
  await write($, `${ID}-host.json`, { character: who, model, ts: Date.now() / 1000 })
}

// 同一个进程里的写入排队（并行的工具调用会同时触发），免得两次整读整写互相覆盖、丢行。
// 两个 Claude Code 进程同时写还可能丢一两行：引擎没有文件锁，这里接受（只是少几行记录，不会写坏格式以外的东西）
let ledgerChain: Promise<void> = Promise.resolve()
function ledger($: EngineInterface, ev: string, tool: string, sid: string, result: string, detail: string): void {
  ledgerChain = ledgerChain.then(() => writeLedger($, ev, tool, sid, result, detail))
}

// 这条事件来自哪个客户端（多桌宠按「角色 + 客户端」各站一只），规则同 crosspet-hook.py 的 detect_client：
// Claude 桌面 App 和终端加载的是同一个 mod，只能看 CLAUDE_CODE_ENTRYPOINT 分，claude-desktop 是桌面，其他值（cli、sdk、IDE 插件）或没有都算终端
async function clientOf($: EngineInterface): Promise<string> {
  let entry: string | undefined
  try { entry = await $.env.get('CLAUDE_CODE_ENTRYPOINT') } catch {}
  return entry === 'claude-desktop' ? 'claude-desktop' : 'claude-cli'
}

// 写状态；同时按会话另外记一份 <角色>-sessions.json（{会话id: {pose, event, ts, client}}），
// 同时开着好几个会话在干活时，桌宠演「手忙脚乱」，每个会话一张小卡片
type State = { pose: string; event: string; tool: string; ts: number }
async function setState($: EngineInterface, state: State): Promise<void> {
  await write($, 'seen-claude-mod', Math.floor(Date.now() / 1000)).catch(() => {})   // 心跳：最近一次收到消息。写数字：write 会 JSON.stringify，传字符串会多一层引号（#44）
  let sid = ''
  try { sid = await $.session.id() } catch {}
  const who = actors.get(sid) ?? ID
  const client = await clientOf($)
  await write($, `${who}-state.json`, state)
  // 另外按客户端写一份 <角色>@<客户端>-state.json（多桌宠时额外那只读它）：不管桌宠开没开多桌宠都写，mod 不知道设置。
  // 主文件已经写好了，这份写不了就算了，不能因为它让 Claude 的事件报错
  await write($, `${who}@${client}-state.json`, { ...state, client }).catch(() => {})
  ledger($, state.event, state.tool, sid, 'shown', `${who} ${state.pose}`)   // 不等它写完：记录不该拖慢状态更新
  await updateSession($, who, sid, state, client)
}
const BIG_JOB_TOOLS = 8

async function ensurePet($: EngineInterface): Promise<void> {
}

type Limit = { kind: string; percentUsed: number; resetsAt?: string }

function poseForTool(tool: string): string {
  const t = tool.toLowerCase()
  if (t === 'askuserquestion') return 'asking'  // 停下来问你问题、让你选选项
  if (/image_gen|imagegen|generate_image|draw|paint/.test(t)) return 'drawing'
  if (/read|grep|glob|list|view|cat/.test(t)) return 'reading'
  if (/write|edit|patch|replace|create/.test(t)) return 'writing'
  if (/web|fetch|browse|search|http/.test(t)) return 'searching'
  if (/agent|task|subagent|delegate/.test(t)) return 'delegating'
  return 'running'
}

// 各窗口显示「剩余」百分比，只给剩得最少的那个标重置时间
function quotaOf(limits: Limit[]) {
  const shown = limits.filter(l => l.kind === 'five_hour' || l.kind === 'seven_day' || l.kind === 'spend_limit')
  if (shown.length === 0) return null
  const top = shown.reduce((a, b) => (b.percentUsed > a.percentUsed ? b : a))
  const pad = (n: number) => String(n).padStart(2, '0')
  const parts = shown.map(l => {
    const label = l.kind === 'five_hour' ? '5小时' : l.kind === 'seven_day' ? '本周' : '花费'
    let piece = `${label} 剩余 ${Math.max(0, 100 - Math.round(l.percentUsed))}%`
    if (l === top && l.resetsAt) {
      const d = new Date(l.resetsAt)
      const soon = d.getTime() - Date.now() < 86_400_000
      piece += ` · ${soon ? `${pad(d.getHours())}:${pad(d.getMinutes())}` : `${d.getMonth() + 1}/${d.getDate()}`} 重置`
    }
    return piece
  })
  // 额度条样式（CrossPet 设置里「额度显示样式：额度条」）用的结构化数据：剩余比例 0–1、重置时刻 Unix 秒
  const bars = shown.map(l => ({
    label: l.kind === 'five_hour' ? '5小时' : l.kind === 'seven_day' ? '本周' : '花费',
    left: Math.max(0, 100 - Math.round(l.percentUsed)) / 100,
    ...(l.resetsAt ? { reset: Math.round(new Date(l.resetsAt).getTime() / 1000) } : {}),
  }))
  return { text: parts.join(' ｜ '), low: top.percentUsed >= 90, bars }
}

export const register: Register = on => {
  let tools = 0

  on('session.start', async ($, e, next) => {
    void ensurePet($).catch(() => {})
    await setState($, { pose: 'idle', event: 'SessionStart', tool: '', ts: Date.now() / 1000 })
    const usage = await $.session.usage()
    const q = quotaOf(usage.rateLimits)
    if (q) await write($, `${ID}-quota.json`, q)
    return next(e)
  })

  on('prompt.submit', async ($, e, next) => {
    void ensurePet($).catch(() => {})
    tools = 0
    await setState($, { pose: 'listening', event: 'UserPromptSubmit', tool: '', ts: Date.now() / 1000 })
    return next(e)
  })

  // 每次向模型发请求前：这次用的是哪个模型（只看主对话，子任务的不算）
  on('turn.step', async function* ($, e, next) {
    if (!e.agentId) await noteModel($, e.model).catch(() => {})
    const r = yield* next(e)
    if (!e.agentId && r?.usage?.model) await noteModel($, r.usage.model).catch(() => {})   // API 报的实际作答模型
    return r
  })

  on('tool.call', async ($, e, next) => {
    tools += 1
    await setState($, { pose: poseForTool(e.tool), event: 'PreToolUse', tool: e.tool, ts: Date.now() / 1000 })
    const r = await next(e)
    const failed = 'deny' in r && r.deny !== undefined ? true : r.isError === true
    await setState($, { pose: failed ? 'oops' : 'thinking', event: 'PostToolUse', tool: e.tool, ts: Date.now() / 1000 })
    return r
  })

  on('turn.complete', async ($, e, next) => {
    const r = await next(e)
    const pose =
      e.reason === 'answer' ? (tools >= BIG_JOB_TOOLS ? 'proud' : 'happy') : e.reason === 'aborted' ? 'surprised' : 'oops'
    tools = 0
    await setState($, { pose, event: 'Stop', tool: '', ts: Date.now() / 1000 })
    return r
  })

  // 要你授权 / MCP 要你填表：只认真的弹到你面前的那一刻（和标准钩子一样用 Notification）。
  // 不用 tool.check 的「ask」判定：auto 模式、PreToolUse 钩子会在弹框前自动放行，那样她干活时会一直举着选项卡
  on('classic.Notification', async ($, e, next) => {
    const kind = String(e.notification_type ?? '').toLowerCase()
    if (kind === 'permission_prompt' || kind === 'elicitation_dialog')
      await setState($, { pose: 'asking', event: 'Notification', tool: '', ts: Date.now() / 1000 })
    return next(e)
  })

  // 压缩上下文（/compact 或自动）：只管主对话，后台预先压缩（precompute）和子任务的不算
  on('session.compact', async ($, e, next) => {
    const shown = (e.trigger === 'manual' || e.trigger === 'auto') && !e.agentId
    if (shown) await setState($, { pose: 'compact', event: 'PreCompact', tool: '', ts: Date.now() / 1000 })
    const r = await next(e)
    // 自动压缩发生在一轮中途，压完接着干活；手动 /compact 压完这一轮就结束了，后面不会再有 Stop，得自己收尾
    if (shown) await setState($, e.trigger === 'manual'
      ? { pose: 'happy', event: 'Stop', tool: '', ts: Date.now() / 1000 }
      : { pose: 'thinking', event: 'PostCompact', tool: '', ts: Date.now() / 1000 })
    return r
  })

  on('session.measure', async ($, e, next) => {
    const q = quotaOf(e.rateLimits.map(l => ({ kind: l.kind, percentUsed: l.percentUsed, resetsAt: l.resetsAt })))
    if (q) await write($, `${ID}-quota.json`, q)
    return next(e)
  })
}
