// The app around the search window: shortcut, menu bar icon and keys.

import AppKit
import Carbon.HIToolbox
import ServiceManagement
import SwiftUI

final class Panel: NSPanel {
    // Borderless windows don't take keys otherwise.
    override var canBecomeKey: Bool { true }
}

@MainActor
final class App: NSObject, NSApplicationDelegate, NSWindowDelegate, NSMenuDelegate {
    static let server = Server(
        url: UserDefaults.standard.string(forKey: "server").flatMap(URL.init) ?? URL(string: "http://localhost:3000")!)
    let search = Search(server: App.server)
    let sources = Sources(server: App.server)
    let panel = Panel(contentRect: NSRect(origin: .zero, size: SearchView.size),
                      styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    let sourcesWindow = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 560, height: 480),
                                 styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: true)
    let icon = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
    let login = NSMenuItem(title: "Start at Login", action: #selector(toggleLogin), keyEquivalent: "")
    var shortcut: EventHotKeyRef?

    func applicationDidFinishLaunching(_: Notification) {
        panel.contentView = NSHostingView(rootView: SearchView(search: search))
        panel.level = .floating
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.delegate = self
        sourcesWindow.title = "Data Sources"
        sourcesWindow.isReleasedWhenClosed = false
        sourcesWindow.contentView = NSHostingView(rootView: SourcesView(sources: sources))
        sourcesWindow.center()
        sources.isOpen = { [sourcesWindow] in sourcesWindow.isVisible }
        search.editSources = { [weak self] in self?.editSources() }
        search.close = { [panel] in panel.orderOut(nil) }
        search.cursor = { [panel] in (panel.firstResponder as? NSTextView)?.selectedRange().location }
        search.moveCursor = { [panel] position in
            // After the field shows the new text.
            DispatchQueue.main.async {
                (panel.firstResponder as? NSTextView)?.setSelectedRange(NSRange(location: position, length: 0))
            }
        }

        let registered = registerShortcut()
        let menu = NSMenu()
        menu.addItem(withTitle: registered ? "Search  ⌃⌥Space" : "Search (⌃⌥Space is taken)",
                     action: #selector(toggle), keyEquivalent: "")
        menu.addItem(withTitle: "Data Sources…", action: #selector(editSources), keyEquivalent: "")
        menu.addItem(login)
        menu.addItem(.separator())
        menu.addItem(withTitle: "Quit", action: #selector(NSApplication.terminate), keyEquivalent: "q")
        menu.delegate = self
        icon.button?.image = NSImage(systemSymbolName: "doc.text.magnifyingglass", accessibilityDescription: "Note Search")
        icon.menu = menu

        NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            MainActor.assumeIsolated { self?.handle(event) ?? false } ? nil : event
        }
    }

    /// Opening the app again shows the window.
    func applicationShouldHandleReopen(_: NSApplication, hasVisibleWindows _: Bool) -> Bool {
        show()
        return false
    }

    /// Whether `event` was a key of the search window.
    func handle(_ event: NSEvent) -> Bool {
        if sourcesWindow.isKeyWindow {
            switch Int(event.keyCode) {
            case kVK_Escape where (sourcesWindow.firstResponder as? NSTextView)?.hasMarkedText() != true:
                sourcesWindow.close()
            case _ where event.modifierFlags.contains(.command) && event.charactersIgnoringModifiers == "w":
                sourcesWindow.close()
            default: return edit(event)
            }
            return true
        }
        guard panel.isKeyWindow else { return false }
        // Return, Escape and the arrows belong to an input method while it composes.
        if (panel.firstResponder as? NSTextView)?.hasMarkedText() == true { return false }
        let command = event.modifierFlags.contains(.command)
        let plain = event.modifierFlags.isDisjoint(with: [.command, .option, .control, .shift])
        let suggesting = !search.suggestions.isEmpty
        switch Int(event.keyCode) {
        case kVK_Escape where suggesting: search.closeSuggestions()
        case kVK_DownArrow where suggesting: search.moveSuggestion(1)
        case kVK_UpArrow where suggesting: search.moveSuggestion(-1)
        case kVK_Escape: panel.orderOut(nil)
        case kVK_DownArrow: search.moveRow(1)
        case kVK_UpArrow: search.moveRow(-1)
        case kVK_RightArrow where plain && search.hasColumns: search.select(search.selected + 1)
        case kVK_LeftArrow where plain && search.hasColumns: search.select(search.selected - 1)
        case kVK_Tab: if !search.tab() { NSSound.beep() }
        case kVK_Return, kVK_ANSI_KeypadEnter: command ? search.reveal() : search.enter()
        case kVK_LeftArrow where command && search.preview.followed != nil: search.preview.goBack()
        case _ where command && event.charactersIgnoringModifiers == ",": editSources()
        case _ where command && event.charactersIgnoringModifiers == "p": search.inPictures.toggle()
        case _ where command && search.inPictures && ["+", "="].contains(event.charactersIgnoringModifiers):
            search.columns -= 1
        case _ where command && search.inPictures && event.charactersIgnoringModifiers == "-": search.columns += 1
        default: return edit(event)
        }
        return true
    }

    /// An app without a main menu has no editing shortcuts.
    func edit(_ event: NSEvent) -> Bool {
        let actions = ["a": #selector(NSText.selectAll), "c": #selector(NSText.copy(_:)),
                       "v": #selector(NSText.paste), "x": #selector(NSText.cut),
                       "z": Selector(("undo:"))]
        guard event.modifierFlags.contains(.command),
              let action = actions[event.charactersIgnoringModifiers ?? ""] else { return false }
        return NSApp.sendAction(action, to: nil, from: self)
    }

    @objc func editSources() {
        panel.orderOut(nil)
        sources.load()
        // The app is not in the Dock, so its window would open behind the others.
        NSApp.activate(ignoringOtherApps: true)
        sourcesWindow.makeKeyAndOrderFront(nil)
    }

    @objc func toggle() { panel.isVisible ? panel.orderOut(nil) : show() }

    func show() {
        // On the screen with the pointer, a little above the middle.
        let screen = NSScreen.screens.first { $0.frame.contains(NSEvent.mouseLocation) } ?? NSScreen.main
        if let area = screen?.visibleFrame {
            panel.setFrameOrigin(NSPoint(x: area.midX - panel.frame.width / 2,
                                         y: area.midY - panel.frame.height / 2 + area.height * 0.08))
        }
        search.loadNames()
        search.preview.load()
        panel.makeKeyAndOrderFront(nil)
        // Typing replaces the last search.
        DispatchQueue.main.async { NSApp.sendAction(#selector(NSText.selectAll), to: nil, from: nil) }
    }

    func windowDidResignKey(_: Notification) { panel.orderOut(nil) }

    func menuWillOpen(_: NSMenu) { login.state = SMAppService.mainApp.status == .enabled ? .on : .off }

    @objc func toggleLogin() {
        do {
            if SMAppService.mainApp.status == .enabled {
                try SMAppService.mainApp.unregister()
            } else {
                try SMAppService.mainApp.register()
            }
        } catch { NSAlert(error: error).runModal() }
    }

    /// Control-Option-Space. This way needs no permission to watch the keyboard.
    func registerShortcut() -> Bool {
        var pressed = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        InstallEventHandler(GetApplicationEventTarget(), { _, _, app in
            MainActor.assumeIsolated { Unmanaged<App>.fromOpaque(app!).takeUnretainedValue().toggle() }
            return noErr
        }, 1, &pressed, Unmanaged.passUnretained(self).toOpaque(), nil)
        return RegisterEventHotKey(UInt32(kVK_Space), UInt32(controlKey | optionKey),
                                   EventHotKeyID(signature: 0x4E53_5243, id: 1),
                                   GetApplicationEventTarget(), 0, &shortcut) == noErr
    }
}

MainActor.assumeIsolated {
    let delegate = App()
    NSApplication.shared.delegate = delegate
    NSApplication.shared.setActivationPolicy(.accessory)
    // Runs until the app quits; the application doesn't keep its delegate.
    withExtendedLifetime(delegate) { NSApplication.shared.run() }
}
