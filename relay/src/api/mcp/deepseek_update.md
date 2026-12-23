更新一个 DeepSeek Harness 实例的状态。只传本次变化，中转服务负责在文件锁内合并。成功时结果是 `null`。

- `kind` 为 `host` 时，`data` 传当前模型路由（`character`、`provider`、`model`）和页面信息。只更新页面时省略路由字段，沿用上次的路由。
- `kind` 为 `focus` 时，传当前进程的 `pid` 和焦点信息 `data`。卸载时传 `data: null`，只移除本进程。页面地址应去掉凭据、查询参数和片段。
- `kind` 为 `quota` 时，传当前进程的 `pid` 和余额或未显示的原因 `data`。首次收到路由前可传 `official` 服务商列表，按上次的服务商决定是否显示余额。不要传 API Key 或登录凭据。
