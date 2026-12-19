"""通过 Freehand 配置里的真实命令向临时 Unix socket 发事件；无需运行桌宠。"""
import json
import os
import socketserver
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class Relay(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        self.server.requests.append((self.path, data))
        self.send_response(200)
        self.send_header('Content-Length', '4')
        self.end_headers()
        self.wfile.write(b'null')

    def log_message(self, *args):
        pass


class FreehandHookTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(dir='/tmp')
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        # 模拟 macOS 首次启动时放好的脚本，让真实 shell 展开模板中的 $HOME。
        hook = self.home / 'Library/Application Support/CrossPet/crosspet-hook.py'
        hook.parent.mkdir(parents=True)
        hook.symlink_to(ROOT / 'integrations/crosspet-hook.py')
        self.fh = self.home / 'free hand'
        self.config = self.fh / 'sessions/s1/config.json'
        self.config.parent.mkdir(parents=True)
        self.state = self.home / '.crosspet'
        self.state.mkdir()
        self.env = dict(HOME=tmp.name, FREEHAND_HOME=str(self.fh), PATH=os.environ['PATH'],
                        CROSSPET_DATA_DIR=tmp.name, CROSSPET_STATE_DIR=str(self.state))
        for name in ('claude', 'gpt'):
            char = self.home / 'CrossPet/characters' / name
            char.mkdir(parents=True)
            (char / 'character.json').touch()
            (char / 'idle.webp').touch()
        subprocess.run([sys.executable, '-S', ROOT / 'tools/integrate.py', 'install', 'freehand'],
                       env=self.env, capture_output=True, check=True)
        self.hooks = json.loads((self.fh / 'config.json').read_text())['hooks']
        server = socketserver.UnixStreamServer(str(self.state / 'relay.sock'), Relay)
        self.requests = server.requests = []
        threading.Thread(target=server.serve_forever, args=(.01,), daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)

    def send(self, name, **fields):
        self.requests.clear()
        event = dict(event=name, session='s1', cwd='secret-dir', command='secret-command', **fields)
        # Freehand 的 stdin 是临时文件，不是管道。
        with tempfile.TemporaryFile() as f:
            f.write(json.dumps(event).encode() + b'\n')
            f.seek(0)
            result = subprocess.run(self.hooks[name][-1]['command'], shell=True, stdin=f, cwd=self.home,
                                    env=self.env, capture_output=True, timeout=5)
        self.assertEqual((result.returncode, result.stdout, result.stderr), (0, b'', b''))
        self.assertNotIn('secret', json.dumps(self.requests))
        writes = {body['file']: body['data'] for route, body in self.requests if route == '/crosspet/write'}
        self.assertIn('seen-freehand', writes)
        route, ledger = self.requests[-1]
        self.assertEqual((route, ledger['name'], ledger['result']), ('/crosspet/ledger', 'freehand', 'shown'))
        return writes

    def test_events_model_switch_and_privacy(self):
        self.config.write_text('{"model":"gpt-6", "other":"secret-setting"}')
        writes = self.send('on_session_start')
        self.assertEqual(writes['gpt-state.json']['pose'], 'idle')
        self.config.write_text('{"model":"claude-opus"}')
        for name, fields, event, pose in [
            ('pre_bash', {}, 'PreToolUse', 'running'),
            ('post_bash', {'exit_code': 0}, 'PostToolUse', 'thinking'),
            ('post_bash', {'exit_code': -9}, 'PostToolUse', 'oops'),
            ('post_turn', {'status': 'replied'}, 'Stop', 'happy'),
            ('post_turn', {'status': 'done'}, 'Stop', 'happy'),
            ('post_turn', {'status': 'stopped_usage_limit'}, 'Stop', 'oops'),
            ('post_turn', {'status': 'error'}, 'Stop', 'oops'),
        ]:
            with self.subTest(name=name, fields=fields):
                writes = self.send(name, **fields)
                state = writes['claude@freehand-state.json']
                self.assertEqual((state['host'], state['session'], state['client']), ('freehand', 's1', 'freehand'))
                self.assertEqual((state['event'], state['pose']), (event, pose))
                self.assertEqual(state['tool'], 'bash' if name.endswith('_bash') else '')
                self.assertEqual(dict(self.requests)['/crosspet/session/update']['who'], 'claude')

    def test_missing_or_unrecognized_model_uses_current_pet(self):
        self.assertIn('current-state.json', self.send('pre_bash'))
        self.config.write_text('{"model":"unrecognized"}')
        self.assertIn('current-state.json', self.send('post_turn', status='done'))

    def test_missing_script_does_not_block_bash(self):
        command = self.hooks['pre_bash'][0]['command'].replace('crosspet-hook.py', 'missing.py')
        result = subprocess.run(command, shell=True, env=self.env, capture_output=True, timeout=5)
        self.assertEqual(result.returncode, 0)
        self.assertIn(b'missing.py', result.stderr)
