#!/usr/bin/env python3
"""安装 / 卸载中转服务 crosspetd。

    python3 tools/install_daemon.py                      # 用 relay/target 里已经编好的 crosspetd
    python3 tools/install_daemon.py -c                   # 先编译再装
    python3 tools/install_daemon.py -s /path/crosspetd   # 装指定的二进制
    python3 tools/install_daemon.py -g [owner/repo]      # 下载 GitHub 最新正式版的 crosspetd
    python3 tools/install_daemon.py --chrome <扩展 ID>    # 顺便装 Chrome 扩展的 native messaging 配置
    python3 tools/install_daemon.py -u                   # 卸载

装好后由 launchd 常驻（登录时启动、退出了自动拉起），日志在 ~/Library/Logs/crosspetd.{out,err}。
"""

from argparse import ArgumentParser, ArgumentDefaultsHelpFormatter, SUPPRESS
from errno import EXDEV
from http.client import HTTPException
from io import IOBase
from os import access, getuid, link, X_OK
from pathlib import Path
from shutil import _samefile as samefile, copy, copyfileobj
from subprocess import run
from tempfile import TemporaryDirectory
from time import sleep
from typing import NoReturn
from urllib.request import urlopen
import filecmp, json, plistlib, re, socket, sys

workspace = Path(__file__).parent.parent.resolve()
relay = workspace / 'relay'

LABEL = 'io.github.crosspet.crosspetd'
PLIST = Path.home() / f'Library/LaunchAgents/{LABEL}.plist'
SOCK = Path.home() / '.crosspet/relay.sock'
# 各版 Chrome 的数据目录（Application Support 下）：装了哪个就给哪个放 native messaging 配置
CHROMES = ['Google/Chrome', 'Google/Chrome Beta', 'Google/Chrome Dev', 'Google/Chrome Canary', 'Chromium']

dry_run = False

try:
	from _colorize import can_colorize, get_colors
	colors = get_colors()
except ImportError:
	def can_colorize(file: IOBase):
		return file.isatty()
	if can_colorize(sys.stdout):
		class C:
			RESET = '\x1b[0m'
			GREEN = '\x1b[32m'
			MAGENTA = '\x1b[35m'
			CYAN = '\x1b[36m'
			GREY = '\x1b[90m'
	else:
		class C:
			RESET = ''
			GREEN = ''
			MAGENTA = ''
			CYAN = ''
			GREY = ''
	colors = C()

def fail(msg) -> NoReturn:
	sys.exit(
		f'install_daemon: \x1b[1;31merror:\x1b[39m {msg}\x1b[0m' if can_colorize(file=sys.stderr) else
		f'install_daemon: error: {msg}'
	)

def say(msg):
	print((f'{colors.CYAN}[dry-run]{colors.RESET} ' if dry_run else '') + msg)

def get_branch():
	try:
		res = run(['git', 'branch', '--show-current'], cwd=workspace, capture_output=True, text=True)
		assert res.returncode == 0, res.stderr
		return res.stdout.strip()
	except:
		return 'dev'

def get_remote():
	branch = get_branch()
	try:
		res = run(['git', 'config', '--get', f'branch.{branch}.remote'], cwd=workspace, capture_output=True, text=True)
		assert res.returncode == 0, res.stderr
		return res.stdout.strip()
	except:
		return 'origin'

def get_default_repo():
	remote = get_remote()
	try:
		res = run(['git', 'remote', 'get-url', remote], cwd=workspace, capture_output=True, text=True)
		assert res.returncode == 0, res.stderr
		m = re.search(r'github\.com[:/](.+?)(?:\.git)?$', res.stdout)
		assert m, f'Failed to extract repo from {res.stdout}'
		return m.group(1)
	except:
		return 'yhx-12243/crosspet'

def parse_args():
	parser = ArgumentParser(description='安装 / 卸载中转服务 crosspetd', formatter_class=lambda prog: ArgumentDefaultsHelpFormatter(prog, max_help_position=48))
	parser.add_argument('-u', '--uninstall', action='store_true', help='卸载：停止服务，删除 launchd 配置、已安装的 crosspetd 和 Chrome 的 native messaging 配置', default=SUPPRESS)
	parser.add_argument('-c', '--compile', action='store_true', help='是否先在 relay/ 里编译', default=SUPPRESS)
	parser.add_argument('-s', '--source', metavar='<executable>', help='已编译的 crosspetd 位置，未指定时在 relay/target 里自动寻找', type=Path, default=SUPPRESS)
	parser.add_argument('-g', '--download', metavar='<owner/repo>', nargs='?', help=f'从 GitHub 最新正式版下载 crosspetd {colors.GREY}(default:{colors.RESET} %(const)s{colors.GREY}){colors.RESET}', const=get_default_repo(), default=SUPPRESS)
	parser.add_argument('-d', '--dest', metavar='<dir>', help='crosspetd 安装的位置', type=Path, default=Path.home() / '.local/bin')
	parser.add_argument('--chrome', metavar='<extension_ID>', help='Chrome 扩展的 ID (见 chrome://extensions)，如果提供则写对应的 native messaging 配置，让 Chrome 扩展能找到 crosspetd', default=SUPPRESS)
	parser.add_argument('-n', '--dry-run', action='store_true', help='只打印要做什么，不真的做', default=SUPPRESS)
	args = parser.parse_args()
	if 'chrome' in args and not re.fullmatch(r'[a-p]{32}', args.chrome):
		parser.error(f'扩展 ID 应该是 32 个 a~p 之间的小写字母：{args.chrome}')
	if 'compile' in args and 'download' in args:
		parser.error('不能同时指定 -c/--compile 和 -g/--download')
	if 'source' in args and 'download' in args:
		parser.error('不能同时指定 -s/--source 和 -g/--download')
	if 'download' in args and not re.fullmatch(r'[\w-]+/(?!\.{1,2}$)[\w.-]+', args.download, re.ASCII):
		parser.error('GitHub 仓库名应为 owner/repo')
	return args

def get_rust_toolchain():
	try:
		out = run(['rustc', '-vV'], capture_output=True, text=True, cwd=relay).stdout
	except OSError:
		return None
	m = re.search(r'^host: (\S+)$', out, re.M)
	return m and m.group(1)

def uninstall(args):
	stop_service()
	if PLIST.exists():
		say(f'rm {PLIST}')
		if not dry_run:
			PLIST.unlink()
	dest = args.dest.expanduser().resolve() / 'crosspetd'
	if dest.is_file():
		say(f'rm {dest}')
		if not dry_run:
			dest.unlink()
	manifests = chrome_manifests()
	for m in manifests:
		if m.is_file():
			say(f'rm {m}')
			if not dry_run:
				m.unlink()
	if SOCK.is_socket():
		say(f'rm {SOCK}')
		if not dry_run:
			SOCK.unlink()
	if not dry_run:
		print('卸载好了。钩子和插件连不上 crosspetd 时不报错，只是桌宠不跟着 AI 动了')

def compile():
	cmd = ['cargo', 'build', '--release', '--bin', 'crosspetd']
	say(' '.join(cmd))
	if dry_run:
		return
	res = run(cmd, cwd=relay)
	if res.returncode:
		fail('编译失败')

def detect_source(compile: bool):
	def go(f: Path):
		return not f.is_symlink() and f.is_file() and access(f, X_OK)

	ts = ([relay / 'target' / t, relay / 'target'] if (t := get_rust_toolchain()) else [relay / 'target'])
	for m in ['release', 'debug']:
		for t in ts:
			if go(f := t / m / 'crosspetd'):
				return f
	for f in relay.rglob('crosspetd'):
		if go(f):
			return f
	if compile:
		return relay / 'target/release/crosspetd'
	fail('relay/target 里没有编好的 crosspetd，请在 -c (编译), -g (从 GitHub 中下载), -s (指定二进制) 中选择一个')

def launchctl(*args, check=False):
	cmd = ['launchctl', *args]
	say(' '.join(cmd))
	if dry_run:
		return 0
	code = run(cmd).returncode
	if check and code:
		fail(f'{" ".join(cmd)} 失败（{code}）')
	return code

def stop_service():
	"""停掉 launchd 管的那份，再停掉手动在后台跑的（`crosspetd & disown` 那种），免得两份抢一个 socket"""
	launchctl('bootout', f'gui/{getuid()}/{LABEL}')
	pids = run(['pgrep', '-x', 'crosspetd'], capture_output=True, text=True).stdout.split()
	if pids:
		say(f'停掉正在运行的 crosspetd：{" ".join(pids)}')
		if not dry_run:
			run(['kill', *pids])
			sleep(0.5)

def wait_socket():
	"""等新的 crosspetd 把 socket 建好、能连上"""
	for _ in range(50):
		try:
			with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
				s.connect(str(SOCK))
			return True
		except OSError:
			sleep(0.1)
	return False

def chrome_manifests():
	support = Path.home() / 'Library/Application Support'
	return [support / c / 'NativeMessagingHosts/io.github.crosspet.json' for c in CHROMES]

def chrome(id, path):
	native = {
		'allowed_origins': [f'chrome-extension://{id}/'],
		'description': 'CrossPet 桌宠联动',
		'name': 'io.github.crosspet',
		'path': path,
		'type': 'stdio',
	}
	manifests = chrome_manifests()
	written = 0
	data = json.dumps(native)
	for i, m in enumerate(manifests):
		# 装了的版本才写（数据目录在）；正式版不管装没装都写，免得一个都没写
		if not (m.parent.parent.is_dir() or i == 0):
			continue
		say(f'写 {m}')
		written += 1
		if not dry_run:
			m.parent.mkdir(parents=True, exist_ok=True)
			m.write_text(data)
	return written

def check_same_content(f1: Path, f2: Path):
	try:
		return filecmp.cmp(f1, f2, shallow=False)
	except OSError:
		return False

def link_then_copy(source: Path, dest: Path):
	say(f'链接或复制 {source} → {dest}')
	if not dry_run:
		dest.parent.mkdir(parents=True, exist_ok=True)
		dest.unlink(missing_ok=True)
		try:
			link(source, dest)   # Path.hardlink_to 要 3.10
		except OSError as e:
			if e.errno == EXDEV:
				copy(source, dest)
			else:
				raise

def install_binary(source: Path, dest: Path, *, move):
	if samefile(source, dest):
		say(f'{source} 和 {dest} 为同一文件，不用复制')
	elif access(dest, X_OK) and check_same_content(source, dest):
		say(f'{source} 和 {dest} 内容一样，不用复制')
	elif move:
		source.replace(dest)
	else:
		link_then_copy(source, dest)

def download(repo: str, dest: Path):
	url = f'https://github.com/{repo}/releases/latest/download/crosspetd'
	say(f'下载 {url} → {dest}')
	if dry_run:
		return
	try:
		dest.parent.mkdir(parents=True, exist_ok=True)
		with TemporaryDirectory(dir=dest.parent) as tmp:
			source = Path(tmp) / 'crosspetd'
			with urlopen(url, timeout=30) as response, source.open('wb') as f:
				copyfileobj(response, f)
				length = response.headers.get('Content-Length')
				if not f.tell() or (length is not None and str(f.tell()) != length):
					fail(f'下载的 crosspetd 为空或不完整：{url}')
			source.chmod(0o755)
			install_binary(source, dest, move=True)
	except (OSError, HTTPException) as e:
		fail(f'下载或安装 crosspetd 失败：{url}（{e}）')

def install(args):
	dest = args.dest.expanduser().resolve() / 'crosspetd'
	if 'download' in args:
		download(args.download, dest)
	else:
		if 'compile' in args:
			compile()
		source = args.source if 'source' in args else detect_source('compile' in args)
		if not dry_run and not (source.is_file() and access(source, X_OK)):
			fail(f'不是可执行文件：{source}')
		install_binary(source, dest, move=False)

	logs = Path.home() / 'Library/Logs'
	plist = {
		'KeepAlive': True,
		'Label': LABEL,
		'Program': str(dest),
		'EnvironmentVariables': {
			'RUST_BACKTRACE': 'full',
			'RUST_LOG': 'info',
		},
		'StandardOutPath': str(logs / 'crosspetd.out'),
		'StandardErrorPath': str(logs / 'crosspetd.err'),
	}
	say(f'写 {PLIST}')
	if not dry_run:
		PLIST.parent.mkdir(parents=True, exist_ok=True)
		logs.mkdir(parents=True, exist_ok=True)
		SOCK.parent.mkdir(parents=True, exist_ok=True)   # socket 建在这里，目录得先有
		with open(PLIST, 'wb') as f:
			plistlib.dump(plist, f)

	stop_service()
	launchctl('bootstrap', f'gui/{getuid()}', str(PLIST), check=True)

	if 'chrome' in args:
		chrome(args.chrome, str(dest))

	if dry_run:
		return
	if wait_socket():
		print(f'{colors.GREEN}装好了：{dest} {colors.MAGENTA}({LABEL}){colors.GREEN}，socket {SOCK}{colors.RESET}')
	else:
		fail(f'服务起来了但连不上 {SOCK}，看看 {logs / "crosspetd.err"}')

def main():
	global dry_run
	args = parse_args()
	dry_run = 'dry_run' in args
	if 'uninstall' in args:
		uninstall(args)
	else:
		install(args)

if __name__ == '__main__':
	main()
