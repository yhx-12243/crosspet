"""Cursor observer hooks -> the CrossPet character for the model each conversation uses."""
import contextlib
import fcntl
import functools
import hashlib
import http.client
import json
import os
from pathlib import Path
import select
import socket
import sys
import time

# 每条事件都带 Cursor 里选的模型（model / model_id）：按它换成对应的角色，和 crosspet-hook.py 的多模型宿主一样。
# 认不出的模型（Cursor 自家的 Composer、Auto……）用接入时指定的角色（命令末尾的参数），没指定就由当前角色来演
FALLBACK = sys.argv[1] if len(sys.argv) > 1 else None

# Same folders as crosspet-hook.py and the shells: the macOS/Linux pet reads /tmp/crosspet.
if os.name == 'nt':
    ROOT = Path(os.environ.get('CROSSPET_DATA_DIR', Path(os.environ['LOCALAPPDATA']) / 'CrossPet'))
    STATE = Path(os.environ.get('CROSSPET_STATE_DIR'), ROOT / 'state')
elif sys.platform.startswith('linux'):
    _xdg = os.environ.get('XDG_DATA_HOME')
    ROOT = Path(os.environ.get('CROSSPET_DATA_DIR'), Path(_xdg) / 'crosspet' if _xdg else Path.home() / '.local/share/crosspet')
    STATE = Path(os.environ.get('CROSSPET_STATE_DIR'), '/tmp/crosspet')
else:
    ROOT = Path(os.environ.get('CROSSPET_DATA_DIR'), Path.home() / 'Library/Application Support/CrossPet')
    STATE = Path(os.environ.get('CROSSPET_STATE_DIR'), '/tmp/crosspet')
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


def character_for_model(model):
    """和 crosspet-hook.py 的 character_for_model 同一套规则（tests/cursor_bridge_test.py 对拍两边）"""
    m = str(model).lower()
    if 'glm' in m or 'zhipu' in m or 'chatglm' in m or 'z.ai' in m or 'zai-' in m:
        return 'glm'
    if 'qwen' in m or 'dashscope' in m or 'bailian' in m or 'tongyi' in m or m == 'coder-model':
        return 'qwen'
    if 'kimi' in m or 'moonshot' in m or 'k3' in m:
        return 'kimi'
    if 'doubao' in m:
        return 'doubao'
    if 'minimax' in m or m.startswith('abab'):
        return 'minimax'
    if 'grok' in m:
        return 'grok'
    if 'deepseek' in m:
        return 'deepseek'
    if 'claude' in m or 'anthropic' in m:
        return 'claude'
    if 'gemini' in m:
        return 'gemini'
    if m.startswith(('gpt', 'o1', 'o3', 'o4', 'codex', 'chatgpt')) or 'openai' in m:
        return 'gpt'
    return None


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
    activity = {'pose': 'thinking', 'event': kind, 'tool': '', 'ts': now}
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
    if True:
        # 这条事件没带模型（老版本 Cursor）：沿用这个会话上次的角色
        character = remember_session_model(sid, mapped)
        # Tools used in this turn. postToolUse / postToolUseFailure fire for every tool,
        # so the after* hooks that repeat the same call are not counted again.
        # tools = 0 if entry.get('terminal') else int(entry.get('tools', 0) or 0)
        if kind == 'stop':
            n = set_turn_tools((sid, generation), reset=True)
            if activity['pose'] == 'happy' and n >= BIG_JOB_TOOLS:
                activity['pose'] = 'proud'
        elif kind in ('postToolUse', 'postToolUseFailure'):
            set_turn_tools((sid, generation))
        # All acceptance decisions and outputs are serialized by the same lock.
        atomic('seen-cursor', int(now))
        if kind == 'sessionEnd':
            relay('session/drop', {
                'who': character,
                'sid': sid,
            })
        else:
            relay('session/update', {
                'who': character,
                'sid': sid,
                'state': activity,
                'client': CLIENT,
            })
        # 切到 Cursor 窗口时按它最近用的模型换角色；认不出的写 null，桌宠不换人
        atomic('cursor-host.json', {'character': None if character == 'current' else character,
                                    'model': model, 'source': 'cursor', 'ts': now})
        atomic(f'{character}-state.json', activity)
        # 多桌宠：另外按客户端写一份 <角色>@cursor-state.json（同 crosspet-hook.py，不管开关开没开都写）。
        # 主文件先写好；这份是附加的，写不了就算了，不能影响主文件和 Cursor
        atomic(f'{character}@{CLIENT}-state.json', {**activity, 'client': CLIENT})
        atomic('cursor-bridge-status.json', {'installed': True, 'last_event': kind, 'ts': now})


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
