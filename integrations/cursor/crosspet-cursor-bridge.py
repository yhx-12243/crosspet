"""Cursor observer hooks -> the CrossPet character for the model each conversation uses."""
import functools
import hashlib
import http.client
import json
import os
import re
from pathlib import Path
import select
import socket
import sys
import time

# 每条事件都带 Cursor 里选的模型（model / model_id）：按它换成对应的角色，和 crosspet-hook.py 的多模型宿主一样。
# 认不出的模型（Cursor 自家的 Composer、Auto……）用接入时指定的角色（命令末尾的参数），没指定就由当前角色来演
FALLBACK = sys.argv[1] if len(sys.argv) > 1 else None
ROOT = Path(os.getenv('CROSSPET_DATA_DIR', Path.home() / 'Library/Application Support/CrossPet'))

# 多桌宠按客户端分：会话条目带 client，另写 <角色>@cursor-state.json（同 crosspet-hook.py 的 detect_client）
CLIENT = 'cursor'
BIG_JOB_TOOLS = 8  # Same as crosspet-hook.py: a turn with this many tools ends 'proud'.
# Poses that mean a conversation is not working right now.
RESTING = ('idle', 'happy', 'proud', 'oops', 'surprised')
OBSERVERS = ('sessionStart', 'sessionEnd', 'beforeSubmitPrompt', 'postToolUse', 'postToolUseFailure',
             'afterShellExecution', 'afterMCPExecution', 'afterFileEdit',
             'afterAgentThought', 'afterAgentResponse', 'subagentStop', 'preCompact', 'stop')


@functools.cache
def get_socket():
    path = Path.home() / ".crosspet/relay.sock"
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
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
        res.read()
    except:
        pass


def read_event():
    """macOS: the same read, waiting with select instead of PeekNamedPipe."""
    fd = sys.stdin.fileno()
    buffer = b''
    end = time.monotonic() + 0.6
    while len(buffer) < 4 * 1024 * 1024:
        wait = end - time.monotonic()
        if wait <= 0 or not select.select([fd], [], [], wait)[0]:
            break
        chunk = os.read(fd, 65536)
        if not chunk:
            break
        buffer += chunk
        if buffer.rstrip().endswith(b'}'):
            try:
                return json.loads(buffer.decode('utf-8-sig'))
            except (ValueError, UnicodeDecodeError):
                pass
    return json.loads(buffer.decode('utf-8-sig'))


def atomic(path, value):
    return relay("write", { "file": path, "data": value })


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


def character_for_model(model):
    """用户自己指定的：数据目录里的 model-characters.json，{"模型名里的一段": "角色 id"}，先于内置规则；中了好几条时字最长的算。更新不会动这个文件。
    这个文件是手写的，写成什么样都不能影响接入：有问题就照内置规则。角色 id 要和 characters 里的文件夹名一字不差（多一个斜杠、大小写不对都不算）"""
    m = str(model).lower()
    try:
        path = ROOT / 'model-characters.json'
        mine = json.loads(path.read_text(encoding='utf-8-sig')) if path.stat().st_size <= 65536 else None
        hits = [(k, c) for k, c in mine.items() if k and k.lower() in m and isinstance(c, str)] if isinstance(mine, dict) else []
        folders = set(os.listdir(ROOT / 'characters')) if hits else ()
        for _, cid in sorted(hits, key=lambda hit: (-len(hit[0]), hit[0])):
            if cid in folders and cid != 'current' and '@' not in cid and installed(cid):
                return cid
    except Exception:
        pass
    return model_rules(m)


def installed(cid):
    d = ROOT / 'characters' / cid
    return (d / 'character.json').is_file() and any((d / ('idle.' + ext)).is_file() for ext in ('png', 'webp'))


def tool_pose(name):
    name = str(name).lower()
    for pose, terms in [('reading', ('read', 'grep', 'glob', 'list', 'codebase')),
                        ('writing', ('write', 'edit', 'patch', 'delete', 'replace')),
                        ('searching', ('browser', 'web', 'search', 'fetch')),
                        ('delegating', ('task', 'agent')),
                        ('running', ('shell', 'bash', 'terminal', 'command', 'exec'))]:
        if any(term in name for term in terms):
            return pose
    return 'thinking'


def _generation(raw):
    return hashlib.sha256(str(raw).encode()).hexdigest()[:20] if raw else ''


def remember_session_model(sid, model):
    data = {"host": CLIENT, "sid": sid}
    if model is not None:
        data["model"] = model
    saved = relay("model", data)
    return model or saved or FALLBACK or 'current'


def set_turn_tools(turn_key, reset=False):
    return relay("turn/tools", {
        "host": CLIENT,
        "turn_key": turn_key,
        "reset": reset,
    })


def active_session(character, now):
    """结束一条对话时，把仍在工作的那条对话连同会话号和轮次一起交给桌宠。"""
    active = relay('prev', {'character': character, 'client': CLIENT, 'active': True})
    # 旧版 crosspetd 会忽略 active，返回上一次的主状态。
    if not isinstance(active, list) or len(active) != 2:
        return None
    sid, card = active
    if not isinstance(sid, str) or not isinstance(card, dict) or now - card.get('ts', 0) >= 180:
        return None
    card.pop('client', None)
    card.update(source=CLIENT, originClient=CLIENT, session=sid)
    # 会话卡上存的是工具动作，主状态用 after 捎带这个动作。
    if card.get('event') == 'PostToolUse' and card.get('tool'):
        card.update(pose='thinking', after=card['pose'], afterTs=card['ts'])
    return card


def handle(event):
    if not isinstance(event, dict) or event.get('hook_event_name') not in OBSERVERS:
        return
    kind = event['hook_event_name']
    identity = event.get('conversation_id') or event.get('session_id')
    if not identity:
        return  # Never conflate unrelated unidentified conversations.
    sid = 'cursor_' + hashlib.sha256(str(identity).encode()).hexdigest()[:20]
    model = str(event.get('model_id') or event.get('model') or '')
    mapped = character_for_model(model) if model else None
    generation = _generation(event.get('generation_id'))
    now = time.time()
    activity = {'pose': 'thinking', 'event': kind, 'tool': '', 'ts': now,
                'source': CLIENT, 'originClient': CLIENT, 'session': sid,
                'turn': generation}
    if kind == 'sessionStart':
        activity.update(pose='idle', event='SessionStart')
    elif kind == 'beforeSubmitPrompt':
        # 你一按发送就到（其他事件都是做完才来）：没有这条的话，短对话她要等 Cursor 回答完才动
        activity.update(pose='listening', event='UserPromptSubmit')
    elif kind == 'sessionEnd':
        activity.update(pose='idle', event='SessionEnd')
    elif kind == 'stop':
        status = event.get('status')
        activity.update(pose='oops' if status == 'error' else 'surprised' if status == 'aborted' else 'happy', event='Stop')
    elif kind == 'postToolUseFailure':
        activity.update(pose='oops', event='PostToolUse')
    elif kind in ('postToolUse', 'afterShellExecution', 'afterMCPExecution', 'afterFileEdit'):
        tool = 'Shell' if kind == 'afterShellExecution' else 'Write' if kind == 'afterFileEdit' else event.get('tool_name', '')
        category = tool_pose(tool)
        activity.update(event='PostToolUse', tool=category, after=category, afterTs=now)
    elif kind == 'subagentStop':
        # Codex writes SubagentStop; the pet waits briefly, then returns to thinking.
        activity.update(pose='thinking', event='SubagentStop')
    elif kind == 'preCompact':
        activity.update(pose='compact', event='PreCompact')

    # 这条事件没带模型（老版本 Cursor）：沿用这个会话上次的角色
    character = remember_session_model(sid, mapped)
    # postToolUse 和 postToolUseFailure 已经覆盖每次工具调用，after* 不重复计数。
    if kind == 'stop':
        n = set_turn_tools((sid, generation), reset=True)
        if activity['pose'] == 'happy' and isinstance(n, int) and n >= BIG_JOB_TOOLS:
            activity['pose'] = 'proud'
    elif kind in ('postToolUse', 'postToolUseFailure'):
        set_turn_tools((sid, generation))
    atomic('seen-cursor', int(now))
    if kind == 'sessionEnd':
        relay('session/drop', {'who': character, 'sid': sid})
    else:
        relay('session/update', {
            'who': character,
            'sid': sid,
            'state': {**activity, 'pose': activity.get('after') or activity['pose']},
            'client': CLIENT,
        })
    if activity['pose'] in RESTING:
        activity = active_session(character, now) or activity
    # 切到 Cursor 窗口时按它最近用的模型换角色；认不出的写 null，桌宠不换人
    atomic('cursor-host.json', {'character': None if character == 'current' else character,
                                'model': model, 'source': 'cursor', 'ts': now})
    atomic(f'{character}-state.json', activity)
    # 多桌宠再按客户端写一份，写不了也不影响主文件和 Cursor。
    atomic(f'{character}@{CLIENT}-state.json', {**activity, 'client': CLIENT})
    atomic('cursor-bridge-status.json', {'installed': True, 'last_event': kind,
           'artwork_ready': character == 'current' or installed(character), 'ts': now})


def main():
    # beforeSubmitPrompt 能拦住消息：回复不合格式 Cursor 会当成「拦下」。所以它和读不懂的事件一律回「放行」，
    # 其余观察事件照旧回 {}（它们没有输出字段）
    reply = '{"continue": true}'
    try:
        event = read_event()
        if isinstance(event, dict) and event.get('hook_event_name') != 'beforeSubmitPrompt':
            reply = '{}'
        handle(event)
    except BaseException:
        # Observer failures must never expose input or interfere with the agent.
        pass
    sys.stdout.write(reply + '\n')
    return 0


if __name__ == '__main__':
    sys.exit(main())
