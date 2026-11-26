import Cocoa

// MARK: 锁屏时也显示（原型，用 SkyLight 私有接口）
// 锁屏界面由 loginwindow 画，普通窗口层级再高也会被盖住。做法同 SkyLightWindow：
// 建一个绝对层级 400（锁屏时的通知中心那一层）的空间，锁屏时把桌宠窗口挪进去，解锁后挪回当前空间。
// 锁屏上只看不点：窗口不接鼠标；气泡、额度、卡片藏起来（锁着屏谁都能看到）；动画照常放。
// 开关：defaults write <域> lockScreen -bool false 关掉（默认开）

// SkyLight 的私有函数，CoreGraphics 以 CGS 开头的名字导出（和 App+ClickThrough.swift 一样，不用另外链接）
@_silgen_name("CGSMainConnectionID")
private func CGSMainConnectionID() -> Int32
@_silgen_name("CGSSpaceCreate")
private func CGSSpaceCreate(_ cid: Int32, _ one: Int32, _ options: CFDictionary?) -> UInt64
@_silgen_name("CGSSpaceSetAbsoluteLevel")
private func CGSSpaceSetAbsoluteLevel(_ cid: Int32, _ space: UInt64, _ level: Int32)
@_silgen_name("CGSShowSpaces")
private func CGSShowSpaces(_ cid: Int32, _ spaces: CFArray)
@_silgen_name("CGSHideSpaces")
private func CGSHideSpaces(_ cid: Int32, _ spaces: CFArray)
@_silgen_name("CGSSpaceDestroy")
private func CGSSpaceDestroy(_ cid: Int32, _ space: UInt64)
@_silgen_name("CGSSpaceAddWindowsAndRemoveFromSpaces")
private func CGSSpaceAddWindowsAndRemoveFromSpaces(_ cid: Int32, _ space: UInt64, _ windows: CFArray, _ flags: Int32)
@_silgen_name("CGSGetActiveSpace")
private func CGSGetActiveSpace(_ cid: Int32) -> UInt64

enum SkyLight {
    private static var lockSpace: UInt64 = 0

    /// 挪到锁屏之上的空间（每次锁屏新建，解锁时拆掉）
    static func raiseAboveLock(_ windows: [Int]) {
        guard !windows.isEmpty else { return }
        let cid = CGSMainConnectionID()
        if lockSpace == 0 {
            lockSpace = CGSSpaceCreate(cid, 1, nil)
            CGSSpaceSetAbsoluteLevel(cid, lockSpace, 400)   // kSLSSpaceAbsoluteLevelNotificationCenterAtScreenLock
            CGSShowSpaces(cid, [lockSpace] as CFArray)
        }
        CGSSpaceAddWindowsAndRemoveFromSpaces(cid, lockSpace, windows as CFArray, 7)
    }

    /// 挪回当前的普通空间（之后由调用的人重设 collectionBehavior，让「所有桌面都显示」重新生效），再把锁屏空间拆掉。
    /// 不拆的话这个层级 400 的空间一直「显示」着，挪回来的窗口会排到所有窗口最上面：盖过菜单栏、程序坞，
    /// 也盖过截屏软件冻结屏幕时铺的遮罩（QQ 截图的遮罩在层级 101），冻住的画面上她还在动
    static func restore(_ windows: [Int]) {
        let cid = CGSMainConnectionID()
        if !windows.isEmpty { CGSSpaceAddWindowsAndRemoveFromSpaces(cid, CGSGetActiveSpace(cid), windows as CFArray, 7) }
        if lockSpace != 0 {
            CGSHideSpaces(cid, [lockSpace] as CFArray)
            CGSSpaceDestroy(cid, lockSpace)
            lockSpace = 0
        }
    }
}

extension App {
    var lockScreenEnabled: Bool { defaults.object(forKey: "lockScreen") as? Bool ?? true }

    /// 锁屏 / 解锁的通知（系统广播，不需要权限）
    func setupLockScreen() {
        let dnc = DistributedNotificationCenter.default()
        dnc.addObserver(forName: .init("com.apple.screenIsLocked"), object: nil, queue: .main) { [weak self] _ in self?.screenLockChanged(true) }
        dnc.addObserver(forName: .init("com.apple.screenIsUnlocked"), object: nil, queue: .main) { [weak self] _ in self?.screenLockChanged(false) }
    }

    func screenLockChanged(_ locked: Bool) {
        screenLocked = locked
        let show = locked && lockScreenEnabled
        guard show != lockScreenActive else { updatePageHidden(); return }
        let panels = [panel!] + companions.values.map(\.panel) + leavingCompanions.map(\.panel)
        if show {
            appLog("锁屏了：挪到锁屏上面显示")
            lockScreenActive = true
            hiddenForFullscreen = false   // 锁屏时没有「全屏程序」可言；checkFullscreen 在锁屏时也不会再收起来
            for p in panels { p.canBecomeVisibleWithoutLogin = true; p.ignoresMouseEvents = true }
            SkyLight.raiseAboveLock(panels.map(\.windowNumber))
            for p in panels { p.orderFrontRegardless() }
        } else {
            appLog("解锁了：挪回桌面")
            lockScreenActive = false
            SkyLight.restore(panels.map(\.windowNumber))
            for p in panels {
                let b = p.collectionBehavior
                p.collectionBehavior = []; p.collectionBehavior = b   // 重新登记「所有桌面都显示」
                p.orderFrontRegardless()
            }
            if layerMode != "always" { orderBelowFrontWindow() }
            syncCompanionWindows()
            checkFullscreen()
        }
        let js = "document.documentElement.classList.toggle('lockscreen', \(show))"
        self.js(js); companionsJS(js)
        updatePageHidden()
    }
}
