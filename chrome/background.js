// CrossPet Chrome 扩展：切到各家模型的聊天网页时，告诉桌宠换成那个角色。
// 做法和 WorkBuddy 之类「一个程序里能用好几家模型」的宿主一样：写 ~/.crosspet/chrome-host.json（{character}），
// 桌宠在 Chrome 处于前台时按它换角色，从别的程序切回 Chrome 时也按它换（见 app/mac/App+Characters.swift 的 hostApp）。
// 不是 AI 网页时写 null：桌宠不换人。
// 通道是 native messaging（io.github.crosspet → crosspetd，见 relay/src/api/chrome.rs），用它现成的 Write 接口。
import { characterForUrl } from './models.js';

const HOST = 'io.github.crosspet';
const FILE = 'chrome-host.json';

// 上次写的是哪个角色：只在变了时才写。同一个网站里点来点去（换个对话，网址就变）不重复写，
// 不然你在 Chrome 里手动给她换了角色，下一次网址变化又被换回去。
// 存在 storage.session：service worker 随时会被回收，内存里的变量留不住
async function lastSent() {
	return (await chrome.storage.session.get('last')).last;
}

async function report(tab, force = false) {
	if (!tab?.url) return;   // 还没加载出网址（新标签页刚开），等 onUpdated
	const { character, site } = characterForUrl(tab.url);
	const key = character ?? '';
	if (!force && (await lastSent()) === key) return;
	await chrome.storage.session.set({ last: key });
	try {
		const res = await chrome.runtime.sendNativeMessage(HOST, {
			type: 'Write',
			file: FILE,
			// 只记域名，不记完整网址（里面有对话 id）
			data: { character, site: character ? site : '', ts: Date.now() / 1000 },
		});
		if (res?.code !== 200) console.warn('CrossPet: 写入失败', res);
	} catch (e) {
		// 桌宠的 native host 没装好（io.github.crosspet.json 没放、路径或扩展 id 不对）
		console.warn('CrossPet: 连不上桌宠', e);
		await chrome.storage.session.remove('last');   // 下次再试
	}
}

async function reportActive(force = false) {
	const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
	await report(tab, force);
}

// 切换标签页
chrome.tabs.onActivated.addListener(({ tabId }) => chrome.tabs.get(tabId).then(t => report(t)).catch(() => {}));
// 当前标签页的网址变了（在地址栏里打开别的网站、单页应用里跳转）
chrome.tabs.onUpdated.addListener((_id, change, tab) => {
	if (change.url && tab.active) report(tab);
});
// 切换 Chrome 窗口（不同窗口里的当前标签页可能是不同的网站）
chrome.windows.onFocusChanged.addListener(id => {
	if (id !== chrome.windows.WINDOW_ID_NONE) reportActive();
});
// 点扩展图标：不管变没变，按当前标签页再写一次（手动换过角色后想换回来）
chrome.action.onClicked.addListener(() => reportActive(true));
