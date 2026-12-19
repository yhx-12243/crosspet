from http.client import HTTPException
from os import PathLike
from subprocess import run, TimeoutExpired
from typing import Any
from urllib.request import urlopen
import json, re

def get_branch(workspace: PathLike[str]) -> str:
	try:
		res = run(['git', 'branch', '--show-current'], cwd=workspace, capture_output=True, text=True)
		assert res.returncode == 0, res.stderr
		return res.stdout.strip()
	except:
		return 'dev'

def get_remote(workspace: PathLike[str]) -> str:
	branch = get_branch(workspace)
	try:
		res = run(['git', 'config', '--get', f'branch.{branch}.remote'], cwd=workspace, capture_output=True, text=True)
		assert res.returncode == 0, res.stderr
		return res.stdout.strip()
	except:
		return 'origin'

def get_default_repo(workspace: PathLike[str]) -> str:
	remote = get_remote(workspace)
	try:
		res = run(['git', 'remote', 'get-url', remote], cwd=workspace, capture_output=True, text=True)
		assert res.returncode == 0, res.stderr
		m = re.search(r'github\.com[:/](.+?)(?:\.git)?$', res.stdout)
		assert m, f'Failed to extract repo from {res.stdout}'
		return m.group(1)
	except:
		return 'yhx-12243/crosspet'

def release_assets(endpoint: str):
	def parse(data):
		release = json.loads(data)
		if not isinstance(release, dict) or not isinstance(release.get('assets'), list):
			raise ValueError('GitHub 发布信息里没有附件列表')
		return release['assets']

	try:
		res = run(['gh', 'api', endpoint], capture_output=True, timeout=15)
		if res.returncode == 0:
			return parse(res.stdout)
	except (OSError, TimeoutExpired, ValueError):
		pass

	try:
		with urlopen(f'https://api.github.com/{endpoint}', timeout=15) as response:
			return parse(response.read())
	except (OSError, HTTPException, ValueError):
		return []

def get_asset(repo: str) -> dict[str, Any]:
	for asset in release_assets(f'repos/{repo}/releases/latest'):
		if isinstance(asset, dict) and asset.get('name') == 'crosspetd' and asset.get('browser_download_url'):
			return asset
	return {
		'browser_download_url': f'https://github.com/{repo}/releases/latest/download/crosspetd'
	}
