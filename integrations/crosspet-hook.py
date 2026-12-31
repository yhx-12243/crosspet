#!/usr/bin/env python3
"""CrossPet 通用钩子脚本：把 AI 的工作状态写给桌宠。

用法（在各 AI 的钩子配置里）：
    python3 crosspet-hook.py <角色id>          # 角色id：claude / gpt / deepseek / gemini
    python3 crosspet-hook.py <角色id> <事件名>  # 事件 JSON 里不带事件名的（Antigravity）
    python3 crosspet-hook.py workbuddy          # 一个程序里能用好几家模型（WorkBuddy、ZCode、Hermes Agent）：按模型选角色
    python3 crosspet-hook.py freehand           # Freehand：按会话配置里的模型选角色
    python3 crosspet-hook.py trae               # TRAE（字节）：事件里没有模型名，默认由豆包来演
    python3 crosspet-hook.py qoder              # Qoder（阿里）：按当前模型选角色，认不出的由千问来演
    python3 crosspet-hook.py minimax            # MiniMax Code（桌面版）：按当前模型选角色，认不出的由 MiniMax 来演
    CROSSPET_CLIENT=my-ai python3 crosspet-hook.py <角色id>  # 第三方独立接入：按自定义客户端分开状态、计数和记录
    python3 crosspet-hook.py --ensure           # 只确保桌宠在跑（没开着就打开；用户手动退出过或关了这个功能就不管）
钩子事件 JSON 从 stdin 传入。认得 Claude Code、Codex、DeepSeek Harness、Gemini CLI、Antigravity 的事件。

只写状态目录（默认 ~/.crosspet，可用环境变量 CROSSPET_STATE_DIR 改）里的两个小文件：
    <角色id>-state.json   当前状态，桌宠读取
    <宿主id>-turn-tools.json  按会话和轮次记录用了几次工具（判断「大活」用）
不影响 AI 本身的行为：一般不向 stdout 输出；Antigravity 要求回一个 JSON，就回空的 {}。
"""
import base64
import functools
import http.client
import json
import os
import re
import select
import socket
import sys
import time
from pathlib import Path

BIG_JOB_TOOLS = 8  # 一轮里用了这么多次工具，结束时「得意」一下
# 已有内置客户端 / 接入名：第三方通过 CROSSPET_CLIENT 传了这些名字时当作没传，免得写进 Codex、Claude Code 等人的账本和状态
RESERVED_CLIENTS = frozenset({
    "claude", "claude-cli", "claude-desktop", "claude-hooks", "claude-mod",
    "gpt", "codex",
    "gemini", "antigravity",
    "deepseek", "grok", "cursor",
    "workbuddy", "zcode", "hermes", "qwen", "qoder", "kimi", "opencode", "trae", "ccgui", "minimax",
    "current",
})


def resolve_custom_client() -> str:
    """第三方独立接入可选传 CROSSPET_CLIENT=<id>：只收小写字母、数字和 -，且不能与已有内置客户端重名"""
    raw = os.getenv("CROSSPET_CLIENT", "")
    if raw and re.fullmatch(r"[a-z0-9-]+", raw) and raw not in RESERVED_CLIENTS:
        return raw
    return ""


character = sys.argv[1] if len(sys.argv) > 1 else "claude"
custom_client = resolve_custom_client()
# 桌宠的数据目录（角色、退出记号）：设了 CROSSPET_DATA_DIR 就用它（测试也靠它），没设时 Windows 在 %LOCALAPPDATA%\CrossPet，Linux 在 XDG_DATA_HOME/crosspet，macOS 在 Application Support
if p := os.getenv("CROSSPET_DATA_DIR"):
    app_data = Path(p)
elif os.name == "nt":
    app_data = Path(os.getenv("LOCALAPPDATA", Path.home() / "AppData/Local")) / "CrossPet"
elif sys.platform.startswith("linux"):
    _xdg_data = os.getenv("XDG_DATA_HOME")
    app_data = (Path(_xdg_data) if _xdg_data else (Path.home() / ".local/share")) / "crosspet"
else:
    app_data = Path.home() / "Library/Application Support/CrossPet"

# ---- 事件记录（反馈「AI 干活时她没反应」用）：数据目录 events/<接入名>.jsonl，每条事件一行，记处理结果 ----
# 只记事件名、工具名、会话 id 的哈希前 6 位、有没有轮次号、结果（shown 演了 / dropped 被哪条规则丢了 / error 出错）。
# 绝不记内容：prompt、工具参数和结果、AI 的回答、对话记录路径、工作目录。只留最近 200 行（超过 240 行时截回 200）。
# 格式和 DeepSeek Harness 插件、Claude Code mod 写的一样，见 docs/架构.md「记录」
LEDGER_KEEP, LEDGER_MAX = 200, 240
ledger_info = {"ev": "", "tool": "", "sid": "", "turn": False}


@functools.cache
def get_socket():
    path = Path.home() / ".crosspet/relay.sock"
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    # 手动给 HTTPConnection 塞 socket 时不会应用它的 timeout；Freehand 的 pre_bash 超时会拦住命令。
    sock.settimeout(0.5)
    sock.connect(str(path))
    return sock


def relay(action: str, data: object):
    try:
        conn = http.client.HTTPConnection("localhost", timeout=0.5)
        conn.sock = get_socket()
        conn.request("POST", f"/crosspet/{action}", body=json.dumps(data), headers={"Content-Type": "application/json; charset=utf-8"})
        res = conn.getresponse()
        if res.status == 200:
            return json.load(res)
    except:
        pass


def integration_name(argv) -> str:
    """接入名（和 integrate.py、反馈里「最近收到消息」用的一样）：钩子的第一个参数是角色 / 宿主名，不完全一样"""
    if custom_client:
        return custom_client
    host = argv[1] if len(argv) > 1 else "claude"
    if host == "claude":
        return "claude-hooks"
    if host == "gpt":
        return "codex"
    if host == "gemini" and len(argv) > 2:   # Antigravity 多带一个事件名参数
        return "antigravity"
    return host


def detect_client(host: str) -> str:
    """这条事件来自哪个客户端（多桌宠按「角色 + 客户端」各站一只）。Claude Code 桌面 App 和终端用的是同一份钩子，
    只能看它给子进程的 CLAUDE_CODE_ENTRYPOINT 分：claude-desktop 是桌面，其他值（cli、sdk、IDE 插件）或没有都算终端。
    别的宿主一个程序就是一个客户端，用接入名（Codex 是 codex；Grok Build 借 Claude 钩子来的，host 已换成 grok）"""
    if custom_client:
        return custom_client
    if host == "claude":
        return "claude-desktop" if os.getenv("CLAUDE_CODE_ENTRYPOINT") == "claude-desktop" else "claude-cli"
    return integration_name([sys.argv[0], host, *sys.argv[2:]])


def ledger(result: str, detail: str) -> None:
    relay("ledger", {
        "name": integration_name(sys.argv),
        **ledger_info,
        "result": result,
        "detail": detail,
    })


def app_started_at():
    """调用这个钩子的 AI 程序是哪个、什么时候打开的：顺着父进程往上找，到系统进程下面那一层为止
    （macOS：launchd；Windows：系统目录里的程序，比如 explorer、svchost，或者虚拟机工具的常驻进程）。
    中间的命令行外壳（cmd、PowerShell）会跳过去。终端里跑的命令行工具找到的是终端程序。返回 (时间, 程序名)"""
    now = time.time()
    import subprocess
    out = subprocess.run(["/bin/ps", "-A", "-o", "pid=,ppid=,etime=,comm="], capture_output=True, text=True, timeout=5).stdout
    procs = {}
    for line in out.splitlines():
        parts = line.split(None, 3)
        if len(parts) == 4:
            days, _, clock = parts[2].rpartition("-")
            secs = 0
            for piece in clock.split(":"):
                secs = secs * 60 + int(piece)
            procs[int(parts[0])] = (int(parts[1]), secs + int(days or 0) * 86400, parts[3])
    pid = os.getpid()
    linux_roots = {"systemd", "init", "hyprland", "sway", "niri", "i3", "gnome-shell", "kwin_wayland", "plasmashell", "xfce4-session", "dbus-daemon"}
    while pid in procs and procs[pid][0] > 1 and procs[pid][0] in procs:
        parent = procs[pid][0]
        p_comm = procs[parent][2].rsplit("/", 1)[-1].lower()
        if sys.platform.startswith("linux") and p_comm in linux_roots:
            break
        pid = parent
    if pid not in procs:
        return 0, ""
    name = procs[pid][2]
    return now - procs[pid][1], (name.split(".app/")[0].rsplit("/", 1)[-1] if ".app/" in name else name.rsplit("/", 1)[-1])


IDLE_SECONDS = 1.5      # 这么久没有新数据进来就不等了（宿主都是一口气写完的）
MAX_SECONDS = 15        # 最多读这么久
MAX_BYTES = 64 << 20    # 最多读这么多（Claude Code 的 PostToolUse 带着工具输出，可能有好几 MB）


def read_chunk(fd: int, timeout: float):
    """读一块：有数据返回 bytes，输入关了返回 b""，等了 timeout 还没数据返回 None"""
    ready, _, _ = select.select([fd], [], [], timeout)
    return os.read(fd, 1 << 16) if ready else None


def read_event():
    """从 stdin 读一个事件 JSON。读到一个完整的就返回，不等输入关闭（#19：Windows 上 Codex 的 app-server
    写完事件不关输入，以前在这里一直等，钩子进程挂着不退，每次留下一个空白终端）。
    没有输入（交互终端）、超时、内容不是 JSON 时返回 None"""
    if sys.stdin is None or sys.stdin.isatty():
        return None
    fd = sys.stdin.fileno()
    buf = b""
    start = time.monotonic()
    decoder = json.JSONDecoder()
    while len(buf) < MAX_BYTES and time.monotonic() - start < MAX_SECONDS:
        chunk = read_chunk(fd, IDLE_SECONDS)
        if not chunk:   # 输入关了（b""）或一阵子没数据（None）：拿读到的试最后一次
            break
        buf += chunk
        if buf.rstrip()[-1:] != b"}":   # 还没到对象的结尾：接着读（不每块都解析，几 MB 的事件也不慢）
            continue
        try:
            # 严格按 UTF-8 解：汉字被切在两块之间时先接着读，凑齐了再解
            return decoder.raw_decode(buf.decode("utf-8").lstrip())[0]
        except (ValueError, UnicodeDecodeError):
            continue
    try:
        # 按 UTF-8 读：Windows 上 Python 默认用系统编码（中文系统是 GBK），事件里一有中文就会解码失败
        return json.loads(buf.decode("utf-8", errors="replace"))
    except ValueError:
        return None


def freehand_event(raw: dict) -> dict:
    # Freehand 0.1.5 把 command、cwd 也放在 stdin。只取动作需要的字段，不把原事件交给中转服务。
    sid = raw.get("session")
    if not isinstance(sid, str) or not re.fullmatch(r"[a-zA-Z0-9_-]+", sid):
        return {}
    kind = raw.get("event")
    out = {"session_id": sid}
    if kind == "on_session_start":
        out["hook_event_name"] = "SessionStart"
    elif kind in ("pre_bash", "post_bash"):
        out["tool_name"] = "bash"
        out["hook_event_name"] = "PreToolUse" if kind == "pre_bash" else "PostToolUse"
        out["error"] = kind == "post_bash" and raw.get("exit_code") != 0
    elif kind == "post_turn":
        # 和 Freehand 的 control.turn 一样，只有这两个状态表示成功。
        out["hook_event_name"] = "Stop" if raw.get("status") in ("replied", "done") else "StopFailure"
    else:
        return {}

    # 钩子不带模型名；/model 会改会话的 config.json，不能用全局默认值或只在启动时读一次。
    home = Path(os.getenv("FREEHAND_HOME", Path.home() / ".freehand"))
    try:
        config = json.loads((home / "sessions" / sid / "config.json").read_text(encoding="utf-8"))
        if isinstance(config, dict) and isinstance(config.get("model"), str):
            out["model"] = config["model"]
    except (OSError, ValueError):
        pass  # 读不到就走公共逻辑：上次记住的模型，或当前角色
    return out


try:
    # CC GUI SDK 的命令执行不提供 stdin；参数中只传白名单元数据，不传对话或工具参数。
    event = json.loads(base64.b64decode(sys.argv[3], validate=True).decode("utf-8")) \
        if len(sys.argv) == 4 and sys.argv[2] == "--event-base64" else read_event()
except:
    event = None
if not isinstance(event, dict):
    ledger("dropped", "bad-json")
    sys.exit(0)

if not custom_client and character == "freehand":
    event = freehand_event(event)
    if not event:
        ledger("dropped", "unknown-event")
        sys.exit(0)

if not custom_client and character == "ccgui":
    try:
        enabled = json.loads((app_data / "ccgui-bridge.json").read_text(encoding="utf-8"))
        token = enabled.get("token") if isinstance(enabled, dict) else None
        if not isinstance(token, str) or not token or token != os.getenv("CROSSPET_CCGUI_TOKEN"):
            raise ValueError("retired bridge")
    except (OSError, ValueError):
        ledger("dropped", "ccgui-disconnected")
        sys.exit(0)

def turn_id_text(value) -> str:
    # Kimi Code 从数字 0 开始计轮。把 0 当成缺失会绕过轮次检查，让子代理的 Stop 提前结束主轮次。
    return str(value) if value or type(value) is int else ""


turn_id = turn_id_text(event.get("turn_id"))
_sid = str(event.get("session_id") or event.get("sessionId") or event.get("conversationId") or "")
_call = event.get("toolCall") if isinstance(event.get("toolCall"), dict) else {}
ledger_info.update(ev=str(event.get("hook_event_name") or (sys.argv[2] if len(sys.argv) > 2 else ""))[:60],
                   tool=str(event.get("tool_name") or _call.get("name", "")).lower()[:60],
                   sid=_sid,
                   turn=bool(turn_id), client=detect_client(character))
_prev_excepthook = sys.excepthook


def _ledger_excepthook(kind, value, tb):
    ledger("error", kind.__name__)
    _prev_excepthook(kind, value, tb)


sys.excepthook = _ledger_excepthook

def cursor_bridge_installed() -> bool:
    """只在 Cursor 确实配置了独立桥时，跳过它导入的 Claude 钩子。卸载后自然恢复旧接入。"""
    try:
        config = json.loads((Path.home() / ".cursor/hooks.json").read_text(encoding="utf-8-sig"))
        hooks = config.get("hooks") if isinstance(config, dict) else None
        if not isinstance(hooks, dict):
            return False
        return any(isinstance(entry, dict) and isinstance(entry.get("command"), str)
                   and any(mark in entry["command"] for mark in ("crosspet-cursor-bridge.py", "crosspet_cursor_bridge.py"))
                   for entries in hooks.values() if isinstance(entries, list) for entry in entries)
    except (OSError, ValueError):
        return False  # 正在写配置 / 未安装时，保留已有 observer 的行为。


# Cursor 会导入 Claude hooks；只在它另有独立桥接时去重，不能让未迁移的用户升级后断联。
if not custom_client and event.get("cursor_version") and cursor_bridge_installed():
    ledger("dropped", "cursor-imported-claude-hook")
    sys.exit(0)

# Grok Build：每个钩子进程都带 GROK_HOOK_EVENT。它还会读 ~/.claude/settings.json 的钩子，那边的 CrossPet 钩子
# 就会以 claude 的名义被它触发：单独接入了 Grok（~/.grok/hooks/crosspet.json）时丢掉，免得同一件事演两遍；
# 没接入时改成 Grok 来演，不能让 Grok 的活算到 Claude 头上
if not custom_client and os.getenv("GROK_HOOK_EVENT") and character != "grok":
    grok_home = Path(os.getenv("GROK_HOME", Path.home() / ".grok"))
    if (grok_home / "hooks/crosspet.json").exists():
        ledger("dropped", "grok-imported-claude-hook")
        sys.exit(0)
    character = "grok"

# TRAE（字节）：每个钩子进程都带 TRAE_PROJECT_DIR。在 TRAE 设置 → Hooks 里打开「导入 CLAUDE 中的 Hooks 配置」后，
# 它也跑 ~/.claude/settings.json 的钩子，CrossPet 的 Claude 钩子就会以 claude 的名义被触发（还带着 CLAUDE_PROJECT_DIR）。
# 和 Grok 一样：单独接入了 TRAE 时丢掉，没接入时改成 TRAE 来演
def trae_hooks_installed() -> bool:
    for d in (".trae-cn", ".trae"):
        try:
            if "crosspet-hook.py" in (Path.home() / d / "hooks.json").read_text(encoding="utf-8"):
                return True
        except (OSError, ValueError):
            pass
    return False


if not custom_client and os.getenv("TRAE_PROJECT_DIR") and character != "trae":
    if trae_hooks_installed():
        ledger("dropped", "trae-imported-claude-hook")
        sys.exit(0)
    character = "trae"
# Grok Build 关闭会话时，在 SessionEnd 之后还会补发一个 reason=shutdown 的 Stop（不是一轮做完）：
# 演了会把刚睡着的她拉回「开心」（10-27 实测）
if not custom_client and os.getenv("GROK_HOOK_EVENT") and event.get("hook_event_name") == "Stop" and event.get("reason") == "shutdown":
    ledger("dropped", "grok-shutdown-stop")
    sys.exit(0)
# Grok Build 的字段是驼峰写法；事件名（hook_event_name）已经是 Claude 的写法
if not custom_client and os.getenv("GROK_HOOK_EVENT"):
    for camel, snake in (("toolName", "tool_name"), ("toolInput", "tool_input"), ("notificationType", "notification_type")):
        if camel in event and snake not in event:
            event[snake] = event[camel]

# Codex 会在对话结束后自己在后台整理记忆（工作目录在 ~/.codex/memories），也会调工具，但不是你让它干的活，
# 而且没有开始 / 结束事件，演了会一直停在思考：工作目录在 Codex 自己的配置目录里的事件都不管。
# 例外：ChatGPT 桌面版的本地项目也放在这里（~/.codex/.chatgpt-projects/<项目>），那是你让它干的活，照常演（#38）
if not custom_client and character == "gpt":
    try:
        codex_home = Path(os.getenv("CODEX_HOME", Path.home() / ".codex")).resolve()
        cwd = Path(str(event.get("cwd") or "")).resolve() if event.get("cwd") else None
        projects = codex_home / ".chatgpt-projects"
        if cwd and (cwd == codex_home or codex_home in cwd.parents) and projects not in cwd.parents:
            ledger("dropped", "codex-memory")
            sys.exit(0)
    except (OSError, ValueError):
        pass

# Codex 桌面版首页的「主动建议」：它在后台开临时对话翻你的文件、邮件、日历来写建议卡片，一打开 Codex、或者隔一阵就跑一次，
# 不是你让它干的活，演了就是「啥都没输入她就开工」，还常常一次开两个、直接进手忙脚乱。
# 这种临时对话不存档：你自己开的对话从一开始就有会话记录文件（事件里的 transcript_path），它们没有。
# 刚开的对话记录文件可能晚一点点才写出来：开头两个事件等一下再判断
if not custom_client and character == "gpt" and "transcript_path" in event:
    tp = str(event.get("transcript_path") or "")
    tries = 6 if event.get("hook_event_name") in ("SessionStart", "UserPromptSubmit") else 1
    for i in range(tries):
        try:
            if tp and Path(tp).exists():
                break
        except (OSError, ValueError):
            pass
        if i + 1 < tries:
            time.sleep(0.1)
    else:
        ledger("dropped", "codex-suggestion")
        sys.exit(0)

arg_event = sys.argv[2] if len(sys.argv) > 2 and sys.argv[2] != "--event-base64" else ""
name = event.get("hook_event_name") or arg_event
source_host = custom_client or character  # 不能用按模型换过的角色来分会话 / 工具计数
client = detect_client(source_host)
ledger_info["client"] = client   # 上面 Grok 可能把宿主换掉了，以这里为准


# ---- 按轮次丢掉迟到的事件（Codex：事件带 turn_id；PR #26 @KQYaili 报的）----
# 沿用上游的会话 + 轮次账本。子任务另记首次看到时所属的主轮次，换轮后不重新归属。
TURN_END = ("Stop", "StopFailure", "StopCancelled", "Interrupt", "SessionEnd")
TURN_KEEP = 24 * 3600


def turn_gate(owner: str, sid: str, tid: str, name: str, child: bool) -> tuple | None:
    """返回 (这条事件要不要演, 工具计数所属的主轮次)。调用者持有整条事件的锁。"""
    return relay("turn/gate", {
        "owner": owner,
        "sid": sid,
        "tid": tid,
        "name": name,
        "child": child,
        "event": event,
    })


# 有 agent_id 的是子代理的事件；Kimi Code 的主代理也带这个字段，值固定是 "main"
is_child = str(event.get("agent_id") or "main") != "main"
turn_sid = str(event.get("session_id") or event.get("sessionId") or event.get("conversationId") or "")
effective_turn = turn_id
if turn_id and turn_sid:
    try:
        allowed, effective_turn = turn_gate(source_host, turn_sid, turn_id, name, is_child)
    except:
        # 记账失败不能让旧事件绕过门禁去改模型路由或可见状态；下一条消息再试。
        allowed = False
    if not allowed:
        ledger("dropped", "turn-finished")
        if arg_event:
            print("{}")
        sys.exit(0)
    if is_child:
        if name == "UserPromptSubmit":
            name = "SubagentStart"
        elif name in TURN_END:
            name = "SubagentStop"


# 心跳：「最近一次收到这个 AI 的消息」，桌宠记下来，设置里能看出「接上了但从没收到过消息」，反馈里也带着。
# 文件名按接入的是哪个 AI 分（Antigravity 和 Gemini CLI 都用 gemini 角色，Antigravity 多带一个事件名参数）
seen_key = custom_client or ("antigravity" if character == "gemini" and len(sys.argv) > 2 else character)
relay("write", {
    "file": f"seen-{seen_key}",
    "data": int(time.time()),
})

# 多模型宿主（WorkBuddy、ZCode、Hermes Agent、Qwen Code、Qoder、Kimi Code、OpenCode、Freehand、MiniMax Code）：事件里带当前模型名就按它选角色；认不出的模型（混元、Kimi、GLM……）
# 宿主有自家模型的（HOST_DEFAULT_MODEL）由自家角色来演；没有的（Hermes、OpenCode、CC GUI）写给「当前角色」（current），桌宠用正在显示的角色演，不换人。当前角色另外记在 <宿主>-host.json，
# 桌宠切到这个程序的窗口时按它换角色
MULTI_MODEL_HOSTS = ("workbuddy", "zcode", "hermes", "qwen", "qoder", "kimi", "opencode", "freehand", "trae", "ccgui", "minimax")
# ZCode 默认用智谱的 GLM；Qwen Code、Qoder默认用千问的Qwen；Kimi Code 默认用Kimi的Kimi。它们只在会话开始时告诉模型名，
# 之后的事件按会话 id 查当时记下的模型
# WorkBuddy 是腾讯自家的：认不出的模型由混元来演（2026-12-28 loki 定）
# TRAE 的钩子事件里一直没有模型名（2026-11 TRAE CN 3.4 实测），只能按默认：字节自家的豆包
HOST_DEFAULT_MODEL = {"workbuddy": "hunyuan", "zcode": "glm", "qwen": "qwen", "qoder": "qwen", "kimi": "kimi", "trae": "doubao", "minimax": "minimax"}
characters_dir = app_data / "characters"
# 自己就有角色、但也能接别家接口的：Claude Code（ANTHROPIC_BASE_URL + 别家模型名）、Codex（换了 model_provider）。
# 按模型换成对应的角色，认不出的模型还是由自己来演。Codex 每条事件都带模型名；Claude Code 只在会话开始时给，
# 另外看环境变量里的模型名和接口地址
SELF_HOSTS = ("claude", "gpt")
# 宿主名同时也是角色名的：它们的 <名字>-sessions.json 被多会话状态占用，记模型要另开一个文件（见 remember_session_model）
NAMED_HOSTS = SELF_HOSTS + ("qwen", "kimi", "minimax")


# Qoder 先把模型的内部代号换成显示名再传给钩子，没读到模型表时直接传代号（Qoder CN 0.6.2）
QODER_MODEL_KEYS = {"gmodel": "glm", "gfmodel": "glm", "gm51model": "glm", "kmodel": "kimi",
                    "dmodel": "deepseek", "dfmodel": "deepseek", "mmodel": "minimax",
                    "qmodel": "qwen", "qfmodel": "qwen", "q37fmodel": "qwen",
                    # 按档位自动选模型：不知道实际是哪家的，千问来演
                    "auto": "qwen", "lite": "qwen", "fast": "qwen", "efficient": "qwen", "performance": "qwen", "ultimate": "qwen"}


# >>> model-map.json 生成的，别手改；改 integrations/model-map.json 再跑 tools/sync_ai_maps.py >>>
def model_rules(m):
    if any(k in m for k in ("glm", "zhipu", "chatglm", "z.ai", "zai-")):
        return "glm"
    if any(k in m for k in ("qwen", "dashscope", "bailian", "tongyi")) or m in ("coder-model",):
        return "qwen"
    if any(k in m for k in ("kimi", "moonshot")) or m.startswith(("k3",)):
        return "kimi"
    if any(k in m for k in ("doubao",)):
        return "doubao"
    if any(k in m for k in ("minimax",)) or m.startswith(("abab",)):
        return "minimax"
    if any(k in m for k in ("hunyuan", "tencent/hy")) or re.search(r"(^|[^a-z0-9])hy[0-9]", m):
        return "hunyuan"
    if any(k in m for k in ("grok",)):
        return "grok"
    if any(k in m for k in ("deepseek",)):
        return "deepseek"
    if any(k in m for k in ("claude", "anthropic")):
        return "claude"
    if any(k in m for k in ("gemini",)):
        return "gemini"
    if any(k in m for k in ("openai",)) or m.startswith(("gpt", "o1", "o3", "o4", "codex", "chatgpt")):
        return "gpt"
    return None
# <<< model-map.json <<<


def character_for_model(model: str):
    """用户自己指定的：数据目录里的 model-characters.json，{"模型名里的一段": "角色 id"}，先于内置规则；中了好几条时字最长的算。更新不会动这个文件。
    这个文件是手写的，写成什么样都不能影响接入：有问题就照内置规则。角色 id 要和 characters 里的文件夹名一字不差（多一个斜杠、大小写不对都不算）"""
    m = model.lower()
    try:
        path = app_data / "model-characters.json"
        mine = json.loads(path.read_text(encoding="utf-8-sig")) if path.stat().st_size <= 65536 else None
        hits = [(k, c) for k, c in mine.items() if k and k.lower() in m and isinstance(c, str)] if isinstance(mine, dict) else []
        folders = set(os.listdir(app_data / "characters")) if hits else ()
        for _, cid in sorted(hits, key=lambda hit: (-len(hit[0]), hit[0])):
            if cid in folders and cid != "current" and "@" not in cid and installed(cid):
                return cid
    except Exception:
        pass
    return model_rules(m)


def qoder_character(model: str):
    """Qoder 的模型名或内部代号（后面可能带 _latest、_38max……）是谁的；认不出是 None"""
    return character_for_model(model) or QODER_MODEL_KEYS.get(re.sub(r"_.*$", "", model.lower()))


def qoder_transcript_model() -> str:
    """Qoder 发消息的事件不带模型名，但在对话里换模型时会先往会话文件里写一行 runtime-config：读最后一行里的代号。
    不读的话要等答完才知道换了模型，发消息时还是旧角色出来。只看文件末尾，读不到、认不出就是空"""
    try:
        with open(str(event.get("transcript_path") or ""), "rb") as f:
            f.seek(max(0, f.seek(0, 2) - 1_000_000))
            lines = f.read().splitlines()
    except (OSError, ValueError):
        return ""
    for line in reversed(lines):
        if b"runtime-config" not in line:
            continue
        try:
            row = json.loads(line)
        except ValueError:
            continue
        if isinstance(row, dict) and row.get("type") == "runtime-config":
            model = row.get("model")
            return model if isinstance(model, str) and qoder_character(model) else ""
    return ""


def remember_session_model(host: str, fallback: str = "") -> str:
    """有的宿主只在会话开始时给模型名：记下来（按会话 id），之后的事件查它"""
    sid = event.get("session_id", event.get("sessionId"))
    model = event.get("model")
    data = {"host": host}
    if sid is not None:
        data["sid"] = sid
    if model is not None:
        data["model"] = model
    saved = relay("model", data)
    return model or saved or fallback or HOST_DEFAULT_MODEL.get(host, "")


def character_for_url(url: str):
    """Claude Code 走别家的兼容接口（ANTHROPIC_BASE_URL）：看接口地址是谁家的。
    DeepSeek、智谱的 Anthropic 兼容接口也收 Claude 的模型名（会换成自家模型），所以地址比模型名可信"""
    u = url.lower()
    if "deepseek.com" in u:
        return "deepseek"
    if "bigmodel.cn" in u or "z.ai" in u or "zhipu" in u:
        return "glm"
    if "moonshot" in u or "kimi" in u:
        return "kimi"
    if "x.ai" in u:   # api.x.ai
        return "grok"
    if "hunyuan" in u:
        return "hunyuan"
    if "minimax" in u:   # api.minimaxi.com、api.minimax.io 的 Anthropic 兼容接口
        return "minimax"
    return None


def hermes_fallback():
    """仅当 Hermes 模型无法识别时才读。角色删除、改为皮肤或配置损坏时照旧交给当前角色。"""
    try:
        pref = json.loads((app_data / "hermes-fallback.json").read_text(encoding="utf-8-sig"))
        cid = pref.get("character") if isinstance(pref, dict) else None
        if not isinstance(cid, str) or not cid or cid in (".", "..", "current") or any(c in cid for c in "/\\:@\0"):
            return None
        folder = characters_dir / cid
        info = json.loads((folder / "character.json").read_text(encoding="utf-8-sig"))
        if isinstance(info, dict) and "skinOf" not in info and not info.get("egg") and any(
                (folder / f"{pose}.{ext}").is_file() for pose in ("idle", "default") for ext in ("webp", "png")):
            return cid
    except (OSError, ValueError):
        pass
    return None


def installed(c) -> bool:
    return bool(c) and (characters_dir / c / "character.json").exists() and \
        any((characters_dir / c / f"idle.{ext}").exists() for ext in ("webp", "png"))


if character in SELF_HOSTS:
    host = character
    # 先看事件里的模型名（Claude Code 会话开始时给的、Codex 每条都给的，是实际要用的那个）；
    # 环境变量只在事件里没有时兜底：CC Switch 之类会把它们写进 settings.json，但 Claude 桌面 App 登录的账号照样走 Anthropic
    env_model = os.getenv("ANTHROPIC_MODEL", "") if host == "claude" else ""
    model = remember_session_model(host, env_model)
    mapped = character_for_model(model) \
        or (character_for_url(os.getenv("ANTHROPIC_BASE_URL", "")) if host == "claude" else None)
    if not installed(mapped):
        mapped = host
    character = mapped
    event["model"] = model
    relay("write", {
        "file": f"{host}-host.json",
        "data": {"character": mapped, "model": model, "ts": time.time()},
    })

if not custom_client and character in MULTI_MODEL_HOSTS:
    host = character
    if host == "qoder" and event.get("hook_event_name") == "UserPromptSubmit" and not event.get("model"):
        event["model"] = qoder_transcript_model()
    model = remember_session_model(host)
    mapped = qoder_character(model) if host == "qoder" else character_for_model(model)
    # 对应的角色还没装（比如还没画立绘的新角色）：当成认不出的模型
    if host == "hermes" and not mapped:
        mapped = hermes_fallback()
    elif mapped and not installed(mapped):
        mapped = None
    # 认不出的模型（促销期的匿名模型等），宿主有自家模型的由自家角色来演（2026-12-22 loki 定，#108）；自家角色没装就还是当前角色
    if not mapped and host in HOST_DEFAULT_MODEL:
        own = model_rules(HOST_DEFAULT_MODEL[host])
        mapped = own if installed(own) else None
    character = mapped or "current"
    event["model"] = model
    if model:
        relay("write", {
            "file": f"{host}-host.json",
            "data": {"character": mapped or "current", "model": model, "ts": time.time()},
        })

call = event.get("toolCall") if isinstance(event.get("toolCall"), dict) else {}  # Antigravity
tool = str(event.get("tool_name") or call.get("name", "")).lower()
# 给本地插件报的「压缩上下文、子任务」开始和结束（app/web/plugin-tasks.js）。下面会把手动压缩的 PostCompact 改名成 Stop，先记原来的。
# Claude Code 没登记 SubagentStart，派活看 Agent / Task 工具；它的 SubagentStop 是登记了的
noted = {"PreCompact": "PreCompact", "PreCompress": "PreCompact", "PostCompact": "PostCompact",
         "SubagentStart": "SubagentStart", "SubagentStop": "SubagentStop"}.get(name, "")
if source_host == "claude" and name == "PreToolUse" and tool in ("agent", "task"):
    noted = "SubagentStart"
tool_input = json.dumps(event.get("tool_input") or call.get("args", ""), ensure_ascii=False).lower()


# Antigravity 的工具名（文档里的名字和内部步骤名都可能出现）
ANTIGRAVITY_TOOLS = {
    "reading": ("view_file", "view_file_outline", "view_code_item", "view_content_chunk", "list_dir", "list_directory",
                "read_file", "find_by_name", "find", "grep_search", "code_search", "find_all_references", "read_notebook", "read_resource"),
    "writing": ("write_to_file", "write_file", "edit_file", "replace_file_content", "multi_replace_file_content", "code_action", "file_change",
                "propose_code", "edit_notebook", "write_blob", "delete_directory", "move"),
    "running": ("run_command", "command_status", "send_command_input", "read_terminal", "shell_exec", "execute_notebook"),
    "searching": ("search_web", "read_url_content", "open_browser_url", "read_browser_page", "browser_subagent"),
    "drawing": ("generate_image",),
    "delegating": ("run_workflow", "invoke_subagent", "send_message"),   # send_message：给子代理捎话
}
# 这些是 Antigravity 内部的记账 / 提问步骤，不算干活
ANTIGRAVITY_IGNORE = ("task_boundary", "notify_user", "planner_response", "ask_question", "ask_permission",
                      "manage_task", "checkpoint", "ephemeral_message", "system_message", "finish", "wait",
                      # 2.0 起：写进度、进出计划模式，不是在干活（#86）
                      "update_focus", "update_steps", "enter_plan_mode", "exit_plan_mode")


# AI 停下来问你问题、让你选选项的工具：Claude Code 的 AskUserQuestion、Codex 的 request_user_input、
# DeepSeek Harness 的 ask_user_question 等
ASYNC_ASKING_TOOLS = ("request_user_input_async", "functions.request_user_input_async")
# Notification 里表示「在等你授权 / 等你填」的类型（Claude Code、Gemini CLI、WorkBuddy；
# TRAE 另有等你回答、等你看方案文档、等你在浏览器里操作）；idle_prompt 是一轮做完后闲着，不算
ASKING_NOTIFICATIONS = ("permission_prompt", "elicitation_dialog", "toolpermission", "agent_needs_input",
                        "ask_user_question", "document_review", "browser_interaction")


# Antigravity 没有「压缩上下文」的钩子，压缩时（20～100 秒）也不发别的事件。但压缩就发生在 PreInvocation 之后、
# 下一次调用模型之前，对话记录里又记着上一次调用用了多少 token：快到上限了，这一次就是去压缩。
# 上限是本机记录里量的（2026-12）：gemini-4 / gemini-helium 系列 51.2 万，gemini-3 系列 25.6 万；
# 只匹配已量过的模型前缀，空模型名、别家模型和未测过的新模型不猜（避免默认按 25.6 万把 51.2 万以上模型误判成压缩）。
# 只取数字、类型、模型名和正文长度，不留、不写对话内容
AGY_COMPACT_AT = 0.993
AGY_COMPACT_LIMITS = (
    (("gemini-4", "gemini-helium"), 512000),
    (("gemini-3",), 256000),
)
AGY_TAIL = 1024 * 1024


def antigravity_compacting() -> bool:
    said = str(event.get("lastUserInput") or "").strip().lower()
    if said.split(None, 1)[:1] == ["/compact"] and event.get("invocationNum") == 0:
        return True   # 你自己打的 /compact
    try:
        with open(str(event.get("transcriptPath") or ""), "rb") as f:
            size = f.seek(0, os.SEEK_END)
            f.seek(max(0, size - AGY_TAIL))
            rows = f.read().splitlines()
    except (OSError, ValueError):
        return False
    added = 0   # 上一次调用之后新进来的内容（工具结果、你说的话），约 4 个字符算 1 个 token
    for raw in reversed(rows):
        try:
            row = json.loads(raw)
        except ValueError:
            continue   # 从中间截开的第一行、正在写的最后一行
        if not isinstance(row, dict):
            continue
        if row.get("type") == "CHECKPOINT":
            return False   # 刚压缩完
        if row.get("type") != "PLANNER_RESPONSE" or not isinstance(row.get("input_tokens"), int):
            added += len(str(row.get("content") or ""))
            continue
        model = str(row.get("model") or "").lower()
        limit = next((cap for prefixes, cap in AGY_COMPACT_LIMITS if any(p in model for p in prefixes)), 0)
        if not limit:
            return False
        used = sum(int(row.get(k) or 0) for k in ("input_tokens", "cache_read_tokens", "output_tokens"))
        return used + added / 4 >= limit * AGY_COMPACT_AT
    return False


# >>> pose-map.json 生成的，别手改；改 integrations/pose-map.json 再跑 tools/sync_ai_maps.py >>>
def pose_for_tool(t: str) -> str:
    if t in ("askuserquestion", "request_user_input", "functions.request_user_input", "ask_user_question", "ask_user", "ask_question", "clarify", "request_user_input_async", "functions.request_user_input_async"):
        return "asking"
    if any(k in t for k in ("image_gen", "imagegen", "generate_image", "video_gen", "draw", "paint")) or any(k in tool_input for k in ("image_gen",)):
        return "drawing"
    if t in ("image_synthesize", "gen_videos", "submit_video_generation", "batch_image_to_video", "batch_text_to_video"):
        return "drawing"
    if t.endswith(("_understand",)) or t in ("workspace_semantic_search", "code_review"):
        return "reading"
    if t.startswith(("assignment_",)):
        return "delegating"
    if t in ("search_files", "session_search", "read_terminal", "vision_analyze"):
        return "reading"
    if any(k in t for k in ("view_image",)) or t in ("find_by_name", "find", "zoom_image", "ls"):
        return "reading"
    if t.startswith(("browser",)) or t in ("read_url_content",):
        return "searching"
    if any(k in t for k in ("read", "grep", "glob", "list", "view", "cat")):
        return "reading"
    if any(k in t for k in ("write", "edit", "patch", "replace", "create")):
        return "writing"
    if any(k in t for k in ("web", "fetch", "browse", "search", "http")):
        return "searching"
    if any(k in t for k in ("agent", "task", "subagent", "delegate")):
        return "delegating"
    return "running"
# <<< pose-map.json <<<


def tool_failed() -> bool:
    if event.get("error"):  # Antigravity
        return True
    resp = event.get("tool_response")
    if isinstance(resp, dict):
        if resp.get("is_error") is True or resp.get("success") is False:
            return True
        if resp.get("error"):
            return True
    return False


# 计数跟原始宿主 + 会话 + 主轮次走，不能让另一段对话的发消息 / Stop 把它清零。
# 没有会话 id 的旧宿主保留一份共享计数；有 id 的宿主即使不带 turn_id 也按会话分开。
turn_key = (turn_sid, effective_turn)


def set_turn_tools(reset=False):
    return relay("turn/tools", {
        "host": source_host,
        "turn_key": turn_key,
        "reset": reset,
    })


pose = None
if arg_event and name == "PostToolUse":
    # Antigravity：不挂 PreToolUse（它要求钩子回答「放行 / 拦截」，会干扰正常的权限确认），
    # 工具跑完时再按工具名显示动作，下一次调用模型（PreInvocation）时回到思考
    agy = next((p for p, names in ANTIGRAVITY_TOOLS.items() if tool in names), None)
    if tool_failed():
        pose = "oops"
    elif not tool or tool in ANTIGRAVITY_IGNORE:
        pose = None
    else:
        set_turn_tools()
        pose = agy or ("searching" if tool.startswith("browser") else pose_for_tool(tool))
    name = "PreToolUse"  # 让桌宠当作「正在用这个工具」显示，而不是「工具结束、回去思考」
elif name in ("PermissionRequest",):
    pose = "asking"  # 等你授权（Codex、Kimi Code）
elif name in ("PermissionResult",):
    pose = "thinking"  # 你点了同意 / 拒绝（Kimi Code）：回去接着干
elif name in ("Elicitation",):
    pose = "asking"  # 等你填信息（Qoder CN）
elif name in ("ElicitationResult",):
    pose = "thinking"  # 填完了：回去接着干
elif name in ("Notification",):
    kind = str(event.get("notification_type", "")).lower()
    message = str(event.get("message", "")).lower()
    if kind in ASKING_NOTIFICATIONS or (not kind and "permission" in message):
        pose = "asking"
elif name in ("SessionStart",):
    pose = "idle"
elif name in ("UserPromptSubmit", "BeforeAgent"):
    set_turn_tools(reset=True)
    pose = "listening"
elif name in ("PreToolUse", "BeforeTool"):
    set_turn_tools()
    pose = pose_for_tool(tool)
elif name in ("PostToolUse", "AfterTool"):
    pose = "oops" if tool_failed() else "thinking"
elif name in ("PostToolUseFailure",):
    pose = "oops"
elif name in ("Stop", "AfterAgent"):
    if event.get("error"):  # Antigravity：出错停下
        pose = "oops"
    else:
        pose = "happy"
    n = set_turn_tools(reset=True)
    if pose == "happy" and isinstance(n, int) and n >= BIG_JOB_TOOLS:
        pose = "proud"
elif name in ("StopFailure",):
    # 这一轮因为出错停下（接口报错、超限……；Claude Code、WorkBuddy）
    pose = "oops"
    name = "Stop"
    set_turn_tools(reset=True)
elif name in ("Interrupt", "StopCancelled"):
    # 被你打断（Codex 的 Interrupt、Grok Build 的 StopCancelled）：吓一跳，然后回去待机；网页把 Stop + surprised 当成「被打断」
    pose = "surprised"
    name = "Stop"
    set_turn_tools(reset=True)
elif name in ("PreCompact", "PreCompress"):
    pose = "compact"  # 压缩上下文：把一大堆东西往小箱子里塞
elif name in ("PostCompact",):
    if str(event.get("trigger", "")).lower() == "manual":
        # 手动 /compact：压完这一轮就结束了，后面不会再有 Stop
        pose = "happy"
        name = "Stop"
        set_turn_tools(reset=True)
    else:
        pose = "thinking"  # 自动压缩发生在一轮中途，压完接着干活
elif name in ("SubagentStart",):
    pose = "delegating"
elif name in ("SubagentStop",):
    pose = "thinking"
elif name in ("BeforeModel", "PreInvocation"):
    pose = "thinking"
    if arg_event and name == "PreInvocation" and antigravity_compacting():
        pose = "compact"
        name = "PreCompact"
elif name in ("SessionEnd",):
    pose = "sleeping"
if name == "PreCompact":
    noted = name   # Antigravity 的压缩是上面推出来的


state = {"pose": pose, "event": name, "tool": tool, "ts": time.time(),
         "host": source_host, "session": turn_sid, "turn": effective_turn,
         "source": integration_name([sys.argv[0], source_host, *sys.argv[2:]]), "originClient": client}
if not turn_sid:
    state["client"] = client
if noted:
    state["recent"] = [{"event": noted, "ts": state["ts"], "turn": effective_turn}]
if is_child:
    state["child"] = True   # 子任务自己在干活：主对话还在压缩，不能因此当成压完了
if pose == "asking" and tool in ASYNC_ASKING_TOOLS:
    state["asyncAskTs"] = state["ts"]
borrowed = False
if pose == "thinking" and name in ("PreInvocation", "PostToolUse", "AfterTool"):
    # 快的工具（ls、读文件、grep）从开始到结束常常不到 0.3 秒，桌宠每 0.3 秒才读一次，
    # 刚写的工具动作会被「回去思考」直接盖掉（Antigravity 甚至几毫秒内就开始下一轮思考）。
    # 所以把它捎带上：桌宠先演完那个动作再进入思考；已经演过的（同一个 afterTs）桌宠会跳过。
    # 按客户端那份读上一条：Claude 桌面和终端同时干活时，主文件里可能是另一边刚写的工具动作。
    # 还没有这份（刚升级、第一次写）就退回读主文件，host / session / turn 的比对照样把别人的挡掉
    prev = relay("prev", {
        "character": character,
        "client": client,
    })
    if isinstance(prev, dict):
        if prev.get("event") == "PreToolUse" and time.time() - float(prev.get("ts", 0)) < 3 \
                and (prev.get("host"), prev.get("session"), prev.get("turn")) == (source_host, turn_sid, effective_turn):
            state.update(after=prev.get("pose"), afterTs=prev.get("ts"), tool=prev.get("tool", ""))
            if prev.get("asyncAskTs"):
                state["asyncAskTs"] = prev["asyncAskTs"]
        elif arg_event and name == "PreInvocation" and prev.get("host") == source_host:
            # Antigravity 派子代理：子代理是新的会话，一派出去就开始思考，上面按会话比对会把「派小帮手」挡掉。
            # 一次派好几个时接着往下捎（同一个 afterTs，桌宠只演一遍）
            carried = prev.get("event") == "PreInvocation" and prev.get("after") == "delegating"
            at = prev.get("afterTs") if carried else prev.get("ts")
            if (carried or (prev.get("event") == "PreToolUse" and prev.get("pose") == "delegating")) and time.time() - float(at or 0) < 3:
                state.update(after="delegating", afterTs=at, tool=prev.get("tool", ""))
                borrowed = True   # 别的会话派的：不算进这个会话自己的卡片

if name == "SessionStart" and str(event.get("source", "")).lower() in ("compact", "resume"):
    # 压缩 / 恢复不是新的一轮。丢掉它，免得把正在做的动作盖成待机。
    ledger("dropped", "session-restart")
    sys.exit(0)


if pose:
    relay("write", {
        "file": f"{character}-state.json",
        "data": state
    })
    # 另外按客户端写一份（多桌宠时额外那只读它）：不管桌宠开没开多桌宠都写，钩子不知道设置。
    # 这份是附加的，写不了只记一笔，主文件已经写好了，不能因为它让钩子报错
    relay("write", {
        "file": f"{character}@{client}-state.json",
        "data": {**state, "client": client}
    })


# 每个对话一张小卡片。中转服务在同一把锁下保留最近的压缩和子任务事件、清掉换模型前的旧卡片。
if turn_sid and (pose or name == "SessionEnd"):
    if name == "SessionEnd":
        relay("session/drop", {
            "who": character,
            "sid": turn_sid,
        })
    else:
        entry = {key: state[key] for key in ("pose", "event", "tool", "ts", "source", "turn", "child", "recent", "asyncAskTs") if key in state}
        if pose == "thinking" and not borrowed:
            entry["pose"] = state.get("after") or pose
        relay("session/update", {
            "who": character,
            "sid": turn_sid,
            "state": entry,
            "client": client,
        })

ledger("shown", f"{character} {pose}") if pose else ledger("dropped", "model-only" if name == "ModelChanged" else "unknown-event")

if arg_event:
    print("{}")
sys.exit(0)
