import type { EngineInterface, Register } from 'claude-code'

// CrossPet × Claude Code（增强版 mod）
// 和标准钩子输出同一种状态（<状态目录>/claude-state.json，另按客户端写 claude@<客户端>-state.json），另外多两样：
// - 额度：session.measure 推来的 5 小时 / 每周窗口 → claude-quota.json
// - 被打断 / 出错：turn.complete 的 reason
// - 压缩上下文：session.compact
// - 等你回答：AskUserQuestion 提问、弹出授权框（Notification）
// 状态目录和桌宠、其他接入一致：CROSSPET_STATE_DIR > Windows 的 %LOCALAPPDATA%\CrossPet\state > macOS 的 ~/.crosspet。

let home: string | undefined;
async function getHome($: EngineInterface): Promise<string> {
  return home ? home : (home = (await $.env.get('HOME'))!)
}

async function relay($: EngineInterface, action: string, data: unknown): Promise<void> {
  const socketPath = `${await getHome($)}/.crosspet/relay.sock`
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
  if (u.includes('hunyuan')) return 'hunyuan'
  if (u.includes('minimax')) return 'minimax'   // api.minimaxi.com、api.minimax.io 的 Anthropic 兼容接口
  return undefined
}
// >>> model-map.json 生成的，别手改；改 integrations/model-map.json 再跑 tools/sync_ai_maps.py >>>
function modelRules(m: string): string | undefined {
  if (['glm', 'zhipu', 'chatglm', 'z.ai', 'zai-'].some(k => m.includes(k))) return 'glm'
  if (['qwen', 'dashscope', 'bailian', 'tongyi'].some(k => m.includes(k)) || ['coder-model'].includes(m)) return 'qwen'
  if (['kimi', 'moonshot'].some(k => m.includes(k)) || ['k3'].some(k => m.startsWith(k))) return 'kimi'
  if (['doubao'].some(k => m.includes(k))) return 'doubao'
  if (['minimax'].some(k => m.includes(k)) || ['abab'].some(k => m.startsWith(k))) return 'minimax'
  if (['hunyuan', 'tencent/hy'].some(k => m.includes(k)) || /(^|[^a-z0-9])hy[0-9]/.test(m)) return 'hunyuan'
  if (['grok'].some(k => m.includes(k))) return 'grok'
  if (['deepseek'].some(k => m.includes(k))) return 'deepseek'
  if (['claude', 'anthropic', 'opus', 'sonnet', 'haiku'].some(k => m.includes(k))) return 'claude'
  if (['gemini'].some(k => m.includes(k))) return 'gemini'
  if (['openai'].some(k => m.includes(k)) || ['gpt', 'o1', 'o3', 'o4', 'codex', 'chatgpt'].some(k => m.startsWith(k)) || /^o[1-9]/.test(m)) return 'gpt'
  return undefined
}
// <<< model-map.json <<<
// 用户自己指定的：数据目录里的 model-characters.json，{"模型名里的一段": "角色 id"}，先于内置规则；中了好几条时字最长的算。更新不会动这个文件
// 手写的文件，写成什么样都不能影响接入：有问题就照内置规则。角色 id 要和 characters 里的文件夹名一字不差
async function characterForModel($: EngineInterface, model: string): Promise<string | undefined> {
  const m = model.toLowerCase()
  try {
    const root = await $.env.get('CROSSPET_DATA_DIR') || `${await getHome($)}/Library/Application Support/CrossPet`
    const chars = `${root}/characters`
    const text = await $.fs.read(`${root}/model-characters.json`)
    const mine: unknown = text.length <= 65536 ? JSON.parse(text.replace(/^\uFEFF/, '')) : null
    if (mine && typeof mine === 'object' && !Array.isArray(mine)) {
      const hits = Object.entries(mine).filter(([k, c]) => k && m.includes(k.toLowerCase()) && typeof c === 'string')
        .sort(([a], [b]) => b.length - a.length || (a < b ? -1 : 1))
      const folders = hits.length ? (await $.fs.list(chars)).map(f => f.name) : []
      for (const [, cid] of hits) {
        if (typeof cid === 'string' && folders.includes(cid) && cid !== 'current' && !cid.includes('@') && await $.fs.exists(`${chars}/${cid}/character.json`)) return cid
      }
    }
  } catch {}
  return modelRules(m)
}
// 会话 id → 正在演的角色（还没看到模型时是 Claude）
const actors = new Map<string, string>()
async function noteModel($: EngineInterface, model: string): Promise<void> {
  if (!model) return
  const sid = await $.session.id()
  const who = await characterForModel($, model) ?? characterForUrl((await $.env.get('ANTHROPIC_BASE_URL')) ?? '') ?? ID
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
type State = { pose: string; event: string; tool: string; ts: number; child?: boolean }
// 同一毫秒派出多个子任务时，插件要能按事件时间区分它们。最近 5 秒的记录由 crosspetd 合并。
let lastPhaseTs = 0
function notePhase(event: string, at: number) {
  lastPhaseTs = Math.max(at, lastPhaseTs + 0.001)
  return { event, ts: lastPhaseTs }
}
// 子任务只往已有会话卡追加事件，不能把已经结束的主对话改回工作中。
async function noteSubagent($: EngineInterface, event: string): Promise<void> {
  const sid = await $.session.id()
  const phase = notePhase(event, Date.now() / 1000)
  await relay($, 'session/update', { who: actors.get(sid) ?? ID, sid, phase, client: await clientOf($) })
}
async function setState($: EngineInterface, state: State, phaseEvent = state.event): Promise<void> {
  await write($, 'seen-claude-mod', Math.floor(Date.now() / 1000)).catch(() => {})   // 心跳：最近一次收到消息。写数字：write 会 JSON.stringify，传字符串会多一层引号（#44）
  let sid = ''
  try { sid = await $.session.id() } catch {}
  const who = actors.get(sid) ?? ID
  const client = await clientOf($)
  const phase = phaseEvent === 'PreCompact' || phaseEvent === 'PostCompact' ? notePhase(phaseEvent, state.ts) : undefined
  const attributed = { ...state, originClient: client, source: "claude-mod", session: sid, ...(phase ? { recent: [phase] } : {}) }
  await write($, `${who}-state.json`, attributed)
  // 另外按客户端写一份 <角色>@<客户端>-state.json（多桌宠时额外那只读它）：不管桌宠开没开多桌宠都写，mod 不知道设置。
  // 主文件已经写好了，这份写不了就算了，不能因为它让 Claude 的事件报错
  await write($, `${who}@${client}-state.json`, { ...attributed, client }).catch(() => {})
  ledger($, state.event, state.tool, sid, 'shown', `${who} ${state.pose}`)   // 不等它写完：记录不该拖慢状态更新
  await updateSession($, who, sid, attributed, client)
}
const BIG_JOB_TOOLS = 8

type Limit = { kind: string; percentUsed: number; resetsAt?: string }

// >>> pose-map.json 生成的，别手改；改 integrations/pose-map.json 再跑 tools/sync_ai_maps.py >>>
function poseRules(t: string): string {
  if (['askuserquestion', 'request_user_input', 'functions.request_user_input', 'ask_user_question', 'ask_user', 'ask_question', 'clarify', 'request_user_input_async', 'functions.request_user_input_async'].includes(t)) return 'asking'
  if (['image_gen', 'imagegen', 'generate_image', 'video_gen', 'draw', 'paint'].some(k => t.includes(k))) return 'drawing'
  if (['image_synthesize', 'gen_videos', 'submit_video_generation', 'batch_image_to_video', 'batch_text_to_video'].includes(t)) return 'drawing'
  if (['_understand'].some(k => t.endsWith(k)) || ['workspace_semantic_search', 'code_review'].includes(t)) return 'reading'
  if (['assignment_'].some(k => t.startsWith(k))) return 'delegating'
  if (['search_files', 'session_search', 'read_terminal', 'vision_analyze'].includes(t)) return 'reading'
  if (['view_image'].some(k => t.includes(k)) || ['find_by_name', 'find', 'zoom_image', 'ls'].includes(t)) return 'reading'
  if (['browser'].some(k => t.startsWith(k)) || ['read_url_content'].includes(t)) return 'searching'
  if (['read', 'grep', 'glob', 'list', 'view', 'cat'].some(k => t.includes(k))) return 'reading'
  if (['write', 'edit', 'patch', 'replace', 'create'].some(k => t.includes(k))) return 'writing'
  if (['web', 'fetch', 'browse', 'search', 'http'].some(k => t.includes(k))) return 'searching'
  if (['agent', 'task', 'subagent', 'delegate'].some(k => t.includes(k))) return 'delegating'
  return 'running'
}
// <<< pose-map.json <<<
const poseForTool = (tool: string) => poseRules(tool.toLowerCase())

// 各窗口显示「剩余」百分比，只给剩得最少的那个标重置时间
function quotaOf(limits: Limit[]) {
  const shown = limits.filter(l => l.kind === 'five_hour' || l.kind === 'seven_day' || l.kind === 'spend_limit')
  if (shown.length === 0) return null
  const bars = shown.map(l => {
    const reset = l.resetsAt ? Math.round(new Date(l.resetsAt).getTime() / 1000) : 0
    return {
      label: l.kind === 'five_hour' ? '5小时' : l.kind === 'seven_day' ? '本周' : '花费',
      left: Math.max(0, 100 - Math.round(l.percentUsed)) / 100,
      ...(reset > 0 ? { reset } : {}),
    }
  })
  return { bars }
}

export const register: Register = on => {
  let tools = 0

  on('session.start', async ($, e, next) => {
    await setState($, { pose: 'idle', event: 'SessionStart', tool: '', ts: Date.now() / 1000 })
    const usage = await $.session.usage()
    const q = quotaOf(usage.rateLimits)
    if (q) await write($, `${ID}-quota.json`, q)
    return next(e)
  })

  on('session.end', async ($, e, next) => {
    const sid = e.sessionId
    if (sid) {
      const who = actors.get(sid) ?? ID
      actors.delete(sid)
      await dropSession($, who, sid)
    }
    return next(e)
  })

  on('prompt.submit', async ($, e, next) => {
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
    const child = e.agentId ? { child: true } : {}
    await setState($, { pose: poseForTool(e.tool), event: 'PreToolUse', tool: e.tool, ts: Date.now() / 1000, ...child })
    const r = await next(e)
    const failed = 'deny' in r && r.deny !== undefined ? true : r.isError === true
    await setState($, { pose: failed ? 'oops' : 'thinking', event: 'PostToolUse', tool: e.tool, ts: Date.now() / 1000, ...child })
    return r
  })

  on('turn.complete', async ($, e, next) => {
    const r = await next(e)
    if (e.agentId) return r   // 子任务也会走到这：主对话还没完，不能演「做完了」、不能清工具数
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

  on('classic.SubagentStart', async ($, e, next) => {
    await noteSubagent($, 'SubagentStart').catch(() => {})
    return next(e)
  })
  on('classic.SubagentStop', async ($, e, next) => {
    await noteSubagent($, 'SubagentStop').catch(() => {})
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
      : { pose: 'thinking', event: 'PostCompact', tool: '', ts: Date.now() / 1000 }, 'PostCompact')
    return r
  })

  on('session.measure', async ($, e, next) => {
    const q = quotaOf(e.rateLimits.map(l => ({ kind: l.kind, percentUsed: l.percentUsed, resetsAt: l.resetsAt })))
    if (q) await write($, `${ID}-quota.json`, q)
    return next(e)
  })
}
