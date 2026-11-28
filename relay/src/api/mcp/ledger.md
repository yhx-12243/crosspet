往某个接入的事件记录里追加一条，排查「AI 干活时桌宠没反应」用。记录在 `Application Support/CrossPet/events/<name>.jsonl`，一行一条，只留最近 200 条（超过 240 条时截回 200 条）。

只记事件名、工具名、会话 id 的哈希、有没有轮次号、处理结果和说明，不记 prompt、工具参数、回答之类的内容。成功时结果是 `null`。
