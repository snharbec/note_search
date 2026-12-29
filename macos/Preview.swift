// Shows the selected file with the preview of the web page: notes formatted,
// documents with their first page, and the typed words marked.

import SwiftUI
import WebKit

@MainActor
final class Preview: NSObject, WKNavigationDelegate, WKScriptMessageHandler {
    let web = WKWebView()
    /// The file that a link in the preview led to, if that is shown.
    private(set) var followed: String?
    private let page: URLRequest
    private var isLoaded = false
    private var wanted: (match: Match?, query: String) = (nil, "")

    init(server: Server) {
        page = server.request("", ["embedded": ""])
        super.init()
        web.navigationDelegate = self
        web.configuration.userContentController.add(self, name: "followed")
        // The window's background shows through.
        web.setValue(false, forKey: "drawsBackground")
        load()
    }

    /// Does nothing if the page is there already.
    func load() {
        if !isLoaded, !web.isLoading { web.load(page) }
    }

    func show(_ match: Match?, query: String) {
        wanted = (match, query)
        followed = nil
        guard isLoaded else { return }
        var file: Any = NSNull(), section: Any = NSNull()
        if let match {
            file = ["filename": match.filename, "title": match.title, "hits": []]
            // Documents start with their first page.
            if let hit = match.hits.first, !match.preview {
                section = ["line": hit.line, "heading": hit.heading ?? ""]
            }
        }
        web.callAsyncJavaScript("await showFile(file, query, section)",
                                arguments: ["file": file, "query": query, "section": section],
                                in: nil, in: .page)
    }

    func goBack() { web.evaluateJavaScript("goBack(); null") }

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        followed = message.body as? String
    }

    func webView(_: WKWebView, didFinish _: WKNavigation!) {
        isLoaded = true
        show(wanted.match, query: wanted.query)
    }

    func webViewWebContentProcessDidTerminate(_: WKWebView) {
        isLoaded = false
        load()
    }

    /// Web links open in the browser. The page itself shows other notes.
    func webView(_: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
        guard action.navigationType == .linkActivated else { return .allow }
        if let url = action.request.url, ["http", "https", "mailto"].contains(url.scheme), url.host != page.url?.host {
            NSWorkspace.shared.open(url)
        }
        return .cancel
    }
}

struct PreviewView: NSViewRepresentable {
    let preview: Preview
    func makeNSView(context _: Context) -> WKWebView { preview.web }
    func updateNSView(_: WKWebView, context _: Context) {}
}
