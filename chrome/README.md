# CrossPet Chrome 扩展（原型）

在 Chrome 里切到各家模型的聊天网页（ChatGPT、Claude、Gemini、DeepSeek、Kimi、豆包、智谱、Grok、千问）时，桌宠换成对应的角色。

## 怎么工作

1. `background.js` 监听切换标签页、当前标签页网址变化、切换窗口，用 `models.js` 按域名认出是哪家（认不出是 `null`）。
2. 角色变了才通过 native messaging（`io.github.crosspet` → `crosspetd`，见 `relay/src/api/chrome.rs`）发一条 `Write`，
   写 `~/.crosspet/chrome-host.json`：`{"character": "gpt" | null, "site": "chatgpt.com", "ts": …}`。只写域名，不写完整网址。
3. 桌宠把 Chrome 当成「一个程序里能用好几家模型」的宿主（和 WorkBuddy 一样）：Chrome 在前台时这个文件一变就换角色，
   从别的程序切回 Chrome 时也按它换；`null`（不是 AI 网页）不换人。要开着设置里的「跟随前台 AI 应用」。

点扩展图标：不管变没变，按当前标签页再写一次（手动换过角色后想换回来）。

## 安装（开发用）

1. `chrome://extensions` 打开「开发者模式」，「加载已解压的扩展程序」选这个 `chrome/` 目录，记下扩展 ID。
2. 把 `io.github.crosspet.json` 复制到 `~/Library/Application Support/Google/Chrome/NativeMessagingHosts/io.github.crosspet.json`，改两处：
   - `path`：`crosspetd` 的绝对路径（比如 `relay/target/aarch64-apple-darwin/release/crosspetd`）
   - `allowed_origins`：`chrome-extension://<上一步的扩展 ID>/`
3. 重新编译、打开桌宠（mac 外壳要认得 Chrome：`App+Characters.swift` 的 `hostApp`）。

扩展的 service worker 控制台（`chrome://extensions` → CrossPet → Service Worker）里能看到「连不上桌宠」之类的提示。

## 测试

```
node --test tests/chrome_models.test.mjs
```
