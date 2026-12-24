import Cocoa

/// 豆包客户端没有钩子，但它把每条消息的进度写进自己的运行日志（sdk_storage/log/saman_frontend_*.log）。
/// 每次轮询读新增的几行，写成和其他接入一样的 doubao-state.json。只认事件名、会话编号和成败，不碰聊天内容。
/// 日志是豆包内部的，不是公开接口：它改了事件名，这里就要跟着改（2026-12-24 按 2.41.16 写的）。
final class DoubaoLog {
    private let dir = NSHomeDirectory() + "/Library/Application Support/Doubao/sdk_storage/log"
    private var offsets: [String: UInt64] = [:]
    private var primed = false
    // 正在回答的会话 → 它的几路记录。同一条消息，主窗口和启动器会各记一路，都结束了才算答完
    private var live: [String: Set<String>] = [:]

    func poll() {
        if !live.isEmpty, NSRunningApplication.runningApplications(withBundleIdentifier: "com.bot.pc.doubao").isEmpty {
            live.keys.forEach { write("sleeping", "SessionEnd", $0) }
            live = [:]
        }
        defer { primed = true }
        guard stateModified(at: dir) != nil, let names = try? FileManager.default.contentsOfDirectory(atPath: dir) else { return }
        for name in names.sorted() where name.hasPrefix("saman_frontend_") {
            var info = stat()
            guard lstat(dir + "/" + name, &info) == 0 else { continue }
            let size = UInt64(info.st_size)
            // 桌宠启动前写下的不补演；之后新建的日志从头读
            guard let from = offsets[name] ?? (primed ? 0 : nil) else { offsets[name] = size; continue }
            guard size > from, let file = FileHandle(forReadingAtPath: dir + "/" + name) else { continue }
            file.seek(toFileOffset: from)
            let data = file.readDataToEndOfFile()
            file.closeFile()
            guard let end = data.lastIndex(of: 10) else { continue }   // 最后一行还没写完，下次再读
            offsets[name] = from + UInt64(end + 1)
            read(data[..<end])
        }
    }

    private static let mark = Data("\"eventName\":\"".utf8)
    private static let events: Set<String> = ["on_message_session_start", "on_message_receiving_start", "deep_thinking_progress_show", "on_message_session_end"]

    private func read(_ data: Data) {
        var at = data.startIndex
        while let hit = data.range(of: Self.mark, in: at..<data.endIndex) {
            at = hit.upperBound
            guard let quote = data[at...].firstIndex(of: 34) else { return }
            let event = String(decoding: data[at..<quote], as: UTF8.self)
            guard Self.events.contains(event) else { continue }
            let lineEnd = data[quote...].firstIndex(of: 10) ?? data.endIndex
            handle(event, String(decoding: data[quote..<lineEnd], as: UTF8.self))
            at = lineEnd
        }
    }

    private func handle(_ event: String, _ line: String) {
        func field(_ name: String) -> String {
            guard let key = line.range(of: "\"\(name)\":") else { return "" }
            return String(line[key.upperBound...].drop { $0 == "\"" }.prefix { $0 != "\"" && $0 != "," && $0 != "}" })
        }
        let session = field("chat_session_id"), scene = field("chat_session_scene")
        switch event {
        case "on_message_session_start":
            if live[session] == nil { write("listening", "UserPromptSubmit", session) }
            live[session, default: []].insert(scene)
        case "on_message_receiving_start":
            if live[session]?.count == 1 { write("writing", "PreToolUse", session) }
        case "deep_thinking_progress_show":
            // 这条没有会话编号，算在正在回答的那个头上
            if let session = live.keys.first { write("thinking", "PreInvocation", session) }
        default:
            guard live[session]?.remove(scene) != nil, live[session] == [] else { return }
            live[session] = nil
            // 停下来的三种：答完、你点了停止（broken；cancel_source 只有其中一路会写）、出错（数字错误码）
            write(field("receive_success") == "1" ? "happy" : field("receive_err") == "broken" ? "surprised" : "oops", "Stop", session)
        }
    }

    /// 和钩子一样写三份：按角色的、按客户端的（多桌宠时额外那只读它）、会话表（决定那只出不出来，TRAE 的会话也记在里面）
    private func write(_ pose: String, _ event: String, _ session: String) {
        let now = Date().timeIntervalSince1970
        let state: [String: Any] = ["pose": pose, "event": event, "tool": "", "ts": now, "host": "doubao", "session": session,
                                    "turn": "", "source": "doubao-log", "originClient": "doubao", "client": "doubao"]
        save(state, "doubao-state.json")
        save(state, "doubao@doubao-state.json")
        let old = (try? Data(contentsOf: stateDir.appendingPathComponent("doubao-sessions.json"))).flatMap { try? JSONSerialization.jsonObject(with: $0) }
        var sessions = (old as? [String: [String: Any]] ?? [:]).filter { now - ($0.value["ts"] as? Double ?? 0) < 600 }
        sessions[session] = event == "SessionEnd" ? nil : ["pose": pose, "event": event, "ts": now, "client": "doubao", "source": "doubao-log", "turn": ""]
        save(sessions, "doubao-sessions.json")
    }

    private func save(_ object: [String: Any], _ name: String) {
        guard let data = try? JSONSerialization.data(withJSONObject: object) else { return }
        try? data.write(to: stateDir.appendingPathComponent(name), options: .atomic)
    }
}
