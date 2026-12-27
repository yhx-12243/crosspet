import Cocoa
import Foundation

final class CloudSyncRuntime {
    // 只存在进程内。读不到或失效时等用户点「立即同步」，避免每次自动保存都弹钥匙串。
    enum Token {
        case unread, cached(String), paused
    }
    var token: Token = .unread
    var generation = 0
    var state: [String: Any]?
    var running = false
    var dirty = false
    var localVersion = 0
    var error: String?
    var message: String?
    var preview: [String: Any]?
    var pendingToken: String?
    var pendingGistId: String?
    var debounceTimer: Timer?
    var periodicTimer: Timer?
    let session: URLSession

    init(session: URLSession = URLSession(configuration: .ephemeral)) {
        self.session = session
    }
}

extension App {
    static let cloudSyncFiles = ["notebook.json", "cards.json", "friendship.json"]
    static let cloudSyncPortableKeys = [
        "names", "skins", "peakSkins", "randomOutfit", "language",
        "quotaStyle", "peakStyle", "aura", "multiPets", "petsRest",
        "mainPet", "soloPet", "showName", "showMinis", "minisFrom",
        "miniSlots", "miniSkip", "eggs", "sitRemind", "sitEvery",
        "waterRemind", "waterEvery", "powerSave", "noSleep",
        "quotaAggregate", "codexResets", "geminiResets",
        "taskSound", "askSound", "cardSounds",
    ]
    var cloudSyncStateFile: URL { root.appendingPathComponent("cloud-sync-state.json") }

    func loadCloudSyncState() -> [String: Any] {
        if let s = cloudSync.state { return s }
        var obj: [String: Any] = [:]
        if let data = try? Data(contentsOf: cloudSyncStateFile),
           let parsed = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] {
            obj = parsed
        }
        if (obj["deviceId"] as? String ?? "").isEmpty {
            obj["deviceId"] = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
            cloudSync.state = obj
            saveCloudSyncState()
        } else {
            cloudSync.state = obj
        }
        return obj
    }

    func saveCloudSyncState() {
        guard let st = cloudSync.state,
              let data = try? JSONSerialization.data(withJSONObject: st, options: [.sortedKeys]) else { return }
        try? data.write(to: cloudSyncStateFile, options: .atomic)
    }

    var cloudSyncConnected: Bool {
        // 设置刷新和每分钟的小本子存档都会走这里，只看本机有没有绑定 Gist。
        let gid = loadCloudSyncState()["gistId"] as? String ?? ""
        return !gid.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var cloudSyncSettingsOn: Bool {
        return loadCloudSyncState()["syncSettings"] as? Bool ?? false
    }

    func cloudSyncStatus() -> [String: Any] {
        let st = loadCloudSyncState()
        var out: [String: Any] = [
            "connected": cloudSyncConnected,
            "syncSettings": cloudSyncSettingsOn,
            "syncing": cloudSync.running,
        ]
        if let gid = st["gistId"] as? String { out["gistId"] = gid }
        if let last = st["lastSyncAt"] { out["lastSyncAt"] = last }
        if let err = cloudSync.error { out["error"] = err }
        if let msg = cloudSync.message { out["message"] = msg }
        if let pv = cloudSync.preview { out["preview"] = pv }
        return out
    }

    func initCloudSyncTimers() {
        if cloudSync.periodicTimer == nil {
            cloudSync.periodicTimer = Timer.scheduledTimer(withTimeInterval: 900, repeats: true) { [weak self] _ in
                guard let self, self.cloudSyncConnected else { return }
                self.runCloudSync(previewOnly: false, force: false)
            }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 8) { [weak self] in
            guard let self, self.ready, self.cloudSyncConnected else { return }
            self.runCloudSync(previewOnly: false, force: false)
        }
    }

    func markCloudSyncDirty() {
        cloudSync.localVersion += 1
        guard cloudSyncConnected else { return }
        cloudSync.dirty = true
        if case .paused = cloudSync.token { return }
        cloudSync.debounceTimer?.invalidate()
        cloudSync.debounceTimer = Timer.scheduledTimer(withTimeInterval: 30, repeats: false) { [weak self] _ in
            guard let self, self.cloudSync.dirty, self.cloudSyncConnected else { return }
            self.runCloudSync(previewOnly: false, force: false)
        }
    }

    func handleCloudSyncCommand(_ cmd: String, msg: [String: Any]) {
        switch cmd {
        case "cloudSyncConnect":
            guard !cloudSync.running else { return }
            let tok = (msg["token"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            let gid = (msg["gistId"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if let ss = msg["syncSettings"] as? Bool {
                var st = loadCloudSyncState(); st["syncSettings"] = ss; cloudSync.state = st; saveCloudSyncState()
            }
            guard !tok.isEmpty else { cloudSync.error = "请先输入 GitHub Token"; pushSettings(); return }
            cloudSync.preview = nil
            cloudSync.pendingToken = tok
            cloudSync.pendingGistId = gid.isEmpty ? nil : gid
            runCloudSync(previewOnly: true, force: true, overrideToken: tok, overrideGistId: cloudSync.pendingGistId)
        case "cloudSyncConfirm":
            if let ss = msg["syncSettings"] as? Bool {
                var st = loadCloudSyncState(); st["syncSettings"] = ss; cloudSync.state = st; saveCloudSyncState()
            }
            guard cloudSync.preview != nil, let tok = cloudSync.pendingToken else { return }
            runCloudSync(previewOnly: false, force: true, overrideToken: tok, overrideGistId: cloudSync.pendingGistId, persistConnection: true)
        case "cloudSyncCancelPreview":
            cloudSync.preview = nil; cloudSync.pendingToken = nil; cloudSync.pendingGistId = nil
            cloudSync.error = nil; cloudSync.message = nil
            pushSettings()
        case "cloudSyncNow":
            runCloudSync(previewOnly: false, force: true)
        case "cloudSyncDisconnect":
            // 旧请求可能在断开之后才收到 401，不能让它再读钥匙串或写回连接。
            cloudSync.generation &+= 1
            cloudSync.running = false
            cloudSync.debounceTimer?.invalidate()
            cloudSync.token = .unread
            CloudSyncTokenStore.clear()
            var st = loadCloudSyncState()
            st.removeValue(forKey: "gistId"); st.removeValue(forKey: "etag")
            st.removeValue(forKey: "lastSyncAt"); st.removeValue(forKey: "cursor")
            cloudSync.state = st; saveCloudSyncState()
            cloudSync.preview = nil; cloudSync.pendingToken = nil; cloudSync.pendingGistId = nil
            cloudSync.error = nil; cloudSync.message = "已断开连接"; cloudSync.dirty = false
            pushSettings()
        case "cloudSyncSet":
            if let ss = msg["syncSettings"] as? Bool {
                var st = loadCloudSyncState(); st["syncSettings"] = ss; cloudSync.state = st; saveCloudSyncState()
                pushSettings()
            }
        default: break
        }
    }

    private func savePreSyncBackup() {
        let fm = FileManager.default
        let backups = root.appendingPathComponent("backups")
        let df = DateFormatter(); df.dateFormat = "yyyyMMdd-HHmmss-SSS"; df.timeZone = TimeZone(secondsFromGMT: 0)
        let dir = backups.appendingPathComponent("pre-sync-\(df.string(from: Date()))")
        for name in Self.cloudSyncFiles {
            let src = root.appendingPathComponent(name)
            guard fm.fileExists(atPath: src.path) else { continue }
            try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
            try? fm.copyItem(at: src, to: dir.appendingPathComponent(name))
        }
        if let items = try? fm.contentsOfDirectory(atPath: backups.path) {
            let sorted = items.filter { $0.hasPrefix("pre-sync-") }.sorted(by: >)
            if sorted.count > 5 {
                for old in sorted.dropFirst(5) { try? fm.removeItem(at: backups.appendingPathComponent(old)) }
            }
        }
    }

    private func gistRequest(method: String, url: URL, token: String, etag: String? = nil, body: [String: Any]? = nil,
                             completion: @escaping (Int, String?, Data?, String?) -> Void) {
        var req = URLRequest(url: url, timeoutInterval: 20)
        req.httpMethod = method
        req.setValue("CrossPet/1.0", forHTTPHeaderField: "User-Agent")
        req.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        if let etag, !etag.isEmpty { req.setValue(etag, forHTTPHeaderField: "If-None-Match") }
        if let body {
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        }
        cloudSync.session.dataTask(with: req) { data, resp, err in
            // 和定时器、设置命令在同一队列更新 Token，断开和重试不会交叉写入。
            DispatchQueue.main.async {
                if let err { completion(0, nil, nil, err.localizedDescription); return }
                let http = resp as? HTTPURLResponse
                let code = http?.statusCode ?? 0
                let nextEtag = http?.value(forHTTPHeaderField: "ETag")
                completion(code, nextEtag, data, (200..<300).contains(code) || code == 304 ? nil : "HTTP \(code)")
            }
        }.resume()
    }

    private func readJSONDict(_ url: URL) -> [String: Any]? {
        guard let data = try? Data(contentsOf: url) else { return nil }
        return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
    }

    private func portableSettingsDict() -> [String: Any] {
        var out: [String: Any] = [:]
        for key in Self.cloudSyncPortableKeys {
            if let v = defaults.object(forKey: key) { out[key] = v }
        }
        return out
    }

    private func evalCloudSyncJSON(_ script: String, completion: @escaping (String?) -> Void) {
        DispatchQueue.main.async { [weak self] in
            guard let self, self.ready else { completion(nil); return }
            self.web.evaluateJavaScript(script) { r, _ in completion(r as? String) }
        }
    }

    func runCloudSync(previewOnly: Bool, force: Bool, overrideToken: String? = nil, overrideGistId: String? = nil,
                      persistConnection: Bool = false) {
        guard !cloudSync.running, overrideToken != nil || cloudSyncConnected else { return }
        if !force, case .paused = cloudSync.token { return }
        cloudSync.running = true; cloudSync.error = nil; cloudSync.message = nil
        pushSettings()
        if let overrideToken {
            // 连接预览和确认只能使用用户刚输入的 Token。
            syncGist(token: overrideToken, canRefresh: false, previewOnly: previewOnly, force: force,
                     overrideGistId: overrideGistId, persistConnection: persistConnection)
        } else if case .cached(let token) = cloudSync.token {
            syncGist(token: token, canRefresh: true, force: force)
        } else {
            syncWithKeychainToken(force: force)
        }
    }

    private func pauseCloudSync(missingToken: Bool) {
        cloudSync.token = .paused
        cloudSync.running = false
        cloudSync.error = missingToken
            ? "无法读取钥匙串中的 GitHub Token，请点「立即同步」重试或断开后重新连接"
            : "GitHub Token 已失效，请更新后点「立即同步」或断开后重新连接"
        pushSettings()
    }

    // SecItemCopyMatching 可能等待用户授权。整个等待期间 running 保持为 true，避免重入。
    private func syncWithKeychainToken(force: Bool, replacing rejected: String? = nil, isRetry: Bool = false) {
        let generation = cloudSync.generation
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let stored = CloudSyncTokenStore.read()
            DispatchQueue.main.async { [weak self] in
                guard let self, self.cloudSync.generation == generation else { return }
                guard let stored, stored != rejected else {
                    self.pauseCloudSync(missingToken: stored == nil)
                    return
                }
                self.cloudSync.token = .cached(stored)
                self.syncGist(token: stored, canRefresh: false, force: force, isRetry: isRetry)
            }
        }
    }

    private func syncGist(token: String, canRefresh: Bool, previewOnly: Bool = false, force: Bool,
                          overrideGistId: String? = nil, persistConnection: Bool = false, isRetry: Bool = false) {
        let generation = cloudSync.generation
        let initialState = loadCloudSyncState()
        let deviceId = initialState["deviceId"] as? String ?? "mac"
        let cursorSnapshot = initialState["cursor"] ?? NSNull()
        let gistId = overrideGistId ?? (initialState["gistId"] as? String)
        let etag = initialState["etag"] as? String

        let finish: (String?, String?) -> Void = { [weak self] err, msg in
            guard let self, self.cloudSync.generation == generation else { return }
            self.cloudSync.running = false
            if let err { self.cloudSync.error = err }
            if let msg { self.cloudSync.message = msg }
            self.pushSettings()
        }

        // 403 也可能是限流或权限不足。只有缓存的 Token 收到 401 才重读一次，
        // 拿到不同的凭据后重新拉取 Gist，避免直接重放之前的写请求。
        func handleUnauthorized(_ code: Int) -> Bool {
            guard code == 401, !previewOnly, !persistConnection else { return false }
            if canRefresh {
                cloudSync.token = .paused
                syncWithKeychainToken(force: true, replacing: token, isRetry: isRetry)
            } else {
                pauseCloudSync(missingToken: false)
            }
            return true
        }

        let proceedWithGist: (String?, String?, [String: Any]?) -> Void = { [weak self] gid, nextEtag, remote in
            guard let self, self.cloudSync.generation == generation else { return }
            if let gid, !gid.isEmpty, remote == nil {
                finish("未读取到云端存档，已中止同步以防覆盖其他设备数据", nil)
                return
            }
            let startLocalVersion = self.cloudSync.localVersion
            let localObj: [String: Any] = [
                "notebook": self.readJSONDict(self.notebookFile) ?? NSNull(),
                "cards": self.readJSONDict(self.cardsFile) ?? NSNull(),
                "friendship": self.readJSONDict(self.friendshipFile) ?? NSNull(),
                "settings": self.portableSettingsDict(),
            ]
            let deviceObj: [String: Any] = [
                "id": deviceId,
                "name": Host.current().localizedName ?? "Mac",
                "platform": "mac",
            ]
            let expectRemote = (gid != nil && !gid!.isEmpty)
            let argsObj: [String: Any] = [
                "local": localObj,
                "remote": remote ?? NSNull(),
                "cursor": cursorSnapshot,
                "device": deviceObj,
                "syncSettings": self.cloudSyncSettingsOn,
                "expectRemote": expectRemote,
                "nowMs": Int64(Date().timeIntervalSince1970 * 1000),
            ]
            self.evalCloudSyncJSON("computeCloudSync(\(Self.json(argsObj)))") { resultJSON in
                guard self.cloudSync.generation == generation else { return }
                guard let resultJSON, let data = resultJSON.data(using: .utf8),
                      let res = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
                    finish("桌宠页面尚未就绪，请稍后再试", nil); return
                }
                if let errMsg = res["error"] as? String, !errMsg.isEmpty {
                    finish(errMsg, nil); return
                }
                if previewOnly {
                    self.cloudSync.pendingGistId = gid
                    self.cloudSync.preview = res["preview"] as? [String: Any]
                    finish(nil, gid != nil ? "已找到云端存档，请核对合并摘要" : "将创建新的私有 Gist 并上传本地存档")
                    return
                }
                self.savePreSyncBackup()
                let changedRemote = res["changedRemote"] as? Bool ?? false
                let rawFiles = res["nextRemoteFiles"] as? [String: String] ?? [:]
                var gistFiles: [String: Any] = [:]
                for (k, v) in rawFiles { gistFiles[k] = ["content": v] }

                let applyLocal: (String?, String?) -> Void = { finalId, finalEtag in
                    DispatchQueue.main.async {
                        guard self.cloudSync.generation == generation else { return }
                        if persistConnection {
                            CloudSyncTokenStore.write(token)
                            self.cloudSync.token = .cached(token)
                            self.cloudSync.pendingToken = nil; self.cloudSync.pendingGistId = nil; self.cloudSync.preview = nil
                        }
                        if self.cloudSync.localVersion != startLocalVersion {
                            var cur = self.loadCloudSyncState()
                            if let finalId, !finalId.isEmpty { cur["gistId"] = finalId }
                            if let finalEtag, !finalEtag.isEmpty { cur["etag"] = finalEtag }
                            self.cloudSync.state = cur; self.saveCloudSyncState()
                            self.cloudSync.dirty = true
                            if !isRetry {
                                self.syncGist(token: token, canRefresh: canRefresh, previewOnly: false, force: true,
                                              overrideGistId: finalId, persistConnection: false, isRetry: true)
                            } else {
                                finish(nil, "本地有新变化，稍后将自动再次同步")
                            }
                            return
                        }
                        if let merged = res["mergedLocal"] as? [String: Any] {
                            if let nb = merged["notebook"] as? [String: Any] { self.saveNotebookFile(nb) }
                            if let cd = merged["cards"] as? [String: Any] { self.saveCardsFile(cd) }
                            if let fr = merged["friendship"] as? [String: Any] { self.saveFriendshipFile(fr) }
                            if self.cloudSyncSettingsOn, let ms = merged["settings"] as? [String: Any] {
                                for (k, v) in ms { defaults.set(v, forKey: k) }
                            }
                            let prog: [String: Any] = ["notebook": merged["notebook"] ?? [:], "friendship": merged["friendship"] ?? [:]]
                            self.js("applySyncedProgress(\(Self.json(prog)))")
                            if let cd = merged["cards"] {
                                self.cardsWeb?.evaluateJavaScript("applySyncedCards(\(Self.json(cd)))", completionHandler: nil)
                            }
                        }
                        var cur = self.loadCloudSyncState()
                        if let cursor = res["nextCursor"] { cur["cursor"] = cursor }
                        if let finalId, !finalId.isEmpty { cur["gistId"] = finalId }
                        if let finalEtag, !finalEtag.isEmpty { cur["etag"] = finalEtag }
                        cur["lastSyncAt"] = Int64(Date().timeIntervalSince1970 * 1000)
                        self.cloudSync.state = cur; self.saveCloudSyncState()
                        self.cloudSync.dirty = false
                        finish(nil, "同步完成")
                    }
                }

                if gid == nil || gid!.isEmpty {
                    let body: [String: Any] = ["public": false, "description": "CrossPet Cloud Sync", "files": gistFiles]
                    self.gistRequest(method: "POST", url: URL(string: "https://api.github.com/gists")!, token: token, body: body) { code, et, data, err in
                        guard err == nil, (200..<300).contains(code) else { finish("创建 Gist 失败：\(err ?? "HTTP \(code)")", nil); return }
                        let created = data.flatMap { (try? JSONSerialization.jsonObject(with: $0)) as? [String: Any] }
                        applyLocal(created?["id"] as? String, et)
                    }
                } else if changedRemote {
                    let body: [String: Any] = ["files": gistFiles]
                    let url = URL(string: "https://api.github.com/gists/\(gid!.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? gid!)")!
                    self.gistRequest(method: "PATCH", url: url, token: token, body: body) { code, et, _, err in
                        guard self.cloudSync.generation == generation, !handleUnauthorized(code) else { return }
                        if (code == 409 || code == 412) && !isRetry {
                            self.syncGist(token: token, canRefresh: canRefresh, previewOnly: false, force: true,
                                          overrideGistId: gid, persistConnection: persistConnection, isRetry: true)
                            return
                        }
                        guard err == nil, (200..<300).contains(code) else { finish("上传 Gist 失败：\(err ?? "HTTP \(code)")", nil); return }
                        applyLocal(gid, et)
                    }
                } else {
                    applyLocal(gid, nextEtag)
                }
            }
        }

        let skipEtag = force || previewOnly || cloudSync.dirty
        let fetchById: (String) -> Void = { gid in
            let url = URL(string: "https://api.github.com/gists/\(gid.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? gid)")!
            self.gistRequest(method: "GET", url: url, token: token, etag: skipEtag ? nil : etag) { code, nextEtag, data, err in
                guard self.cloudSync.generation == generation, !handleUnauthorized(code) else { return }
                if code == 304 {
                    if !self.cloudSync.dirty {
                        var cur = self.loadCloudSyncState()
                        if let nextEtag, !nextEtag.isEmpty { cur["etag"] = nextEtag }
                        cur["lastSyncAt"] = Int64(Date().timeIntervalSince1970 * 1000)
                        self.cloudSync.state = cur; self.saveCloudSyncState()
                        finish(nil, "已是最新")
                    } else if !isRetry {
                        self.syncGist(token: token, canRefresh: canRefresh, previewOnly: false, force: true,
                                      overrideGistId: gid, persistConnection: persistConnection, isRetry: true)
                    } else {
                        finish("云端状态未更新，请稍后重试", nil)
                    }
                    return
                }
                guard err == nil, let data, let gistObj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
                    finish("读取 Gist 失败：\(err ?? "HTTP \(code)")", nil); return
                }
                let files = gistObj["files"] as? [String: [String: Any]] ?? [:]
                let truncated = files.compactMap { (name, info) -> (String, URL)? in
                    guard name.hasPrefix("crosspet-"), info["truncated"] as? Bool == true,
                          let raw = info["raw_url"] as? String, let u = URL(string: raw) else { return nil }
                    return (name, u)
                }
                var overrides: [String: String] = [:]
                var unauthorized = false
                var failedRaw: String?
                let group = DispatchGroup()
                for (name, rawUrl) in truncated {
                    group.enter()
                    self.gistRequest(method: "GET", url: rawUrl, token: token) { rc, _, rdata, rerr in
                        if rc == 401 { unauthorized = true }
                        if (200..<300).contains(rc), let rdata, let text = String(data: rdata, encoding: .utf8) {
                            overrides[name] = text
                        } else {
                            if failedRaw == nil { failedRaw = "\(name)（\(rerr ?? "HTTP \(rc)")）" }
                        }
                        group.leave()
                    }
                }
                group.notify(queue: .main) {
                    guard self.cloudSync.generation == generation else { return }
                    if unauthorized, handleUnauthorized(401) { return }
                    if let failedRaw {
                        finish("读取云端分片失败：\(failedRaw)", nil)
                        return
                    }
                    self.evalCloudSyncJSON("JSON.stringify(CloudSync.parseRemoteGist(\(Self.json(gistObj)), \(Self.json(overrides))))") { parsedJSON in
                        guard let parsed = parsedJSON?.data(using: .utf8).flatMap({ (try? JSONSerialization.jsonObject(with: $0)) as? [String: Any] }) else {
                            finish("解析云端存档失败，已中止同步以防覆盖其他设备数据", nil)
                            return
                        }
                        proceedWithGist(gid, nextEtag, parsed)
                    }
                }
            }
        }

        if let gid = gistId, !gid.isEmpty {
            fetchById(gid)
        } else {
            gistRequest(method: "GET", url: URL(string: "https://api.github.com/gists?per_page=100")!, token: token) { code, _, data, err in
                guard self.cloudSync.generation == generation else { return }
                guard err == nil, let data, let list = (try? JSONSerialization.jsonObject(with: data)) as? [[String: Any]] else {
                    finish("读取 Gist 列表失败：\(err ?? "HTTP \(code)")", nil); return
                }
                self.evalCloudSyncJSON("JSON.stringify(CloudSync.findSyncGist(\(Self.json(list))))") { foundJSON in
                    guard self.cloudSync.generation == generation else { return }
                    let found = foundJSON?.data(using: .utf8).flatMap { (try? JSONSerialization.jsonObject(with: $0)) as? [String: Any] }
                    if let fid = found?["id"] as? String, !fid.isEmpty { fetchById(fid) }
                    else { proceedWithGist(nil, nil, nil) }
                }
            }
        }
    }
}
