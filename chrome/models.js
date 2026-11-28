// 网页聊天的网址 → 角色 id。按域名认（和 crosspet-hook.py 的 character_for_url 一个思路：地址比模型名可信），
// 各家的网页版聊天和开放平台都算；认不出返回 null（不是 AI 网页，桌宠不换人）。
// 只看域名（加上少数要看路径的），不看对话 id 之类的内容。

// [角色 id, 域名（本身或子域名都算）]
const SITES = [
	['gpt', ['chatgpt.com', 'chat.openai.com', 'platform.openai.com', 'sora.com']],
	['claude', ['claude.ai', 'console.anthropic.com', 'platform.claude.com']],
	['gemini', ['gemini.google.com', 'aistudio.google.com']],
	['deepseek', ['chat.deepseek.com', 'platform.deepseek.com']],
	['kimi', ['kimi.com', 'kimi.moonshot.cn', 'platform.moonshot.cn', 'platform.moonshot.ai']],
	['doubao', ['doubao.com', 'console.volcengine.com/ark']],
	['glm', ['chatglm.cn', 'chat.z.ai', 'z.ai', 'bigmodel.cn']],
	['grok', ['grok.com', 'x.com/i/grok', 'console.x.ai']],
	['qwen', ['chat.qwen.ai', 'qwen.ai', 'tongyi.aliyun.com', 'qianwen.com', 'www.qianwen.com', 'bailian.console.aliyun.com']],
];

function matches(url, pattern) {
	const slash = pattern.indexOf('/');
	const domain = slash < 0 ? pattern : pattern.slice(0, slash);
	const path = slash < 0 ? '' : pattern.slice(slash);
	const host = url.hostname.toLowerCase();
	if (host !== domain && !host.endsWith('.' + domain)) return false;
	return !path || url.pathname === path || url.pathname.startsWith(path + '/');
}

/** 网址 → { character, site }；不是 AI 网页（或者不是 http/https）时 character 为 null */
export function characterForUrl(href) {
	let url;
	try {
		url = new URL(href);
	} catch {
		return { character: null, site: '' };
	}
	if (url.protocol !== 'https:' && url.protocol !== 'http:') return { character: null, site: '' };
	for (const [character, patterns] of SITES) {
		if (patterns.some(p => matches(url, p))) return { character, site: url.hostname };
	}
	return { character: null, site: url.hostname };
}
