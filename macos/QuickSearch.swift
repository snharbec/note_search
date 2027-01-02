// The search window: a field, the results and a preview of the selected one.
// Searching and opening files is done by `note_search web`.

import AppKit
import SwiftUI

struct Hit: Decodable {
    struct Line: Decodable {
        let line: Int
        let text: String
    }
    let line: Int
    let heading: String?
    let text: String
    let lines: [Line]?
    var content: String { lines.map { $0.map(\.text).joined(separator: "\n") } ?? text }
}

struct Mail: Decodable {
    let from: String
    let to: String
    let attachments: String
}

struct Match: Decodable, Identifiable {
    let filename: String
    let title: String
    let type: String?
    let source: String
    let updated: Double?
    let preview: Bool
    let start: String?
    let mail: Mail?
    let hits: [Hit]
    var id: String { filename }

    /// Documents and images open in their own program, everything else in Emacs.
    static func isDocument(_ filename: String) -> Bool {
        ["pdf", "docx", "doc", "xlsx", "xlsm", "xls", "ods", "jpg", "jpeg", "png", "tif", "tiff", "heic",
         "webp", "eml", "emlx", "msg"]
            .contains((filename as NSString).pathExtension.lowercased())
    }
}

struct Found: Decodable {
    let matches: [Match]
}

struct DataSource: Decodable {
    /// What the server needs to know to save it.
    struct Entry: Encodable {
        let name: String
        let dir: String
        let code: Bool
        let mail: Bool
    }
    let name: String
    let dir: String
    let code: Bool
    let mail: Bool
    let count: Int
    let editable: Bool
    let status: String?
    var entry: Entry { Entry(name: name, dir: dir, code: code, mail: mail) }
}

struct DataSources: Decodable {
    let sources: [DataSource]
    let canEdit: Bool
    enum CodingKeys: String, CodingKey {
        case sources, canEdit = "can_edit"
    }
}

struct Failure: LocalizedError {
    let errorDescription: String?
}

/// The JSON API of `note_search web`.
struct Server {
    let url: URL

    func find(_ query: String, inNames: Bool) async throws -> [Match] {
        let query = ["mode": inNames ? "files" : "content", "q": query]
        return try JSONDecoder().decode(Found.self, from: await send(request("api/find", query))).matches
    }

    /// The names in `list`: tags, links, attributes or attribute-values.
    func values(_ list: String, _ query: [String: String] = [:]) async -> [String] {
        struct Values: Decodable { let values: [String] }
        guard let data = try? await send(request("api/\(list)", query)) else { return [] }
        return (try? JSONDecoder().decode(Values.self, from: data))?.values ?? []
    }

    func dataSources() async throws -> DataSources {
        try JSONDecoder().decode(DataSources.self, from: await send(request("api/sources")))
    }

    /// Makes `entries` the sources of the config file.
    func save(_ entries: [DataSource.Entry]) async throws {
        try await send("PUT", "api/sources", JSONEncoder().encode(entries))
    }

    /// `action` is open, edit or reveal.
    func ask(to action: String, _ filename: String, line: Int) async throws {
        try await send("POST", "api/\(action)",
                       JSONSerialization.data(withJSONObject: ["filename": filename, "line": line]))
    }

    func explain(_ error: Error) -> String {
        (error as? URLError)?.code == .cannotConnectToHost
            ? "note_search is not running at \(url.absoluteString)" : error.localizedDescription
    }

    func request(_ path: String, _ query: [String: String] = [:]) -> URLRequest {
        var parts = URLComponents(url: url.appendingPathComponent(path), resolvingAgainstBaseURL: false)!
        if !query.isEmpty {
            parts.queryItems = query.map { URLQueryItem(name: $0.key, value: $0.value) }
            // A plus sign would arrive as a space.
            parts.percentEncodedQuery = parts.percentEncodedQuery?.replacingOccurrences(of: "+", with: "%2B")
        }
        return URLRequest(url: parts.url!, timeoutInterval: 20)
    }

    private func send(_ method: String, _ path: String, _ json: Data) async throws {
        var request = request(path)
        request.httpMethod = method
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = json
        _ = try await send(request)
    }

    private func send(_ request: URLRequest) async throws -> Data {
        let (data, response) = try await URLSession.shared.data(for: request)
        guard let status = (response as? HTTPURLResponse)?.statusCode, 200..<300 ~= status else {
            throw Failure(errorDescription: String(decoding: data.prefix(300), as: UTF8.self))
        }
        return data
    }
}

@MainActor
final class Search: ObservableObject {
    @Published var query = "" { didSet { if query != oldValue { search(); suggest() } } }
    @Published var inNames = false { didSet { search() } }
    /// Whether the results are pictures in columns instead of a list.
    @Published var inPictures = UserDefaults.standard.bool(forKey: "pictures") {
        didSet { UserDefaults.standard.set(inPictures, forKey: "pictures") }
    }
    /// How many pictures are next to each other, and so their size.
    static let columnRange = 1...5
    @Published var columns = UserDefaults.standard.object(forKey: "pictureColumns") as? Int ?? 3 {
        didSet {
            let allowed = min(max(columns, Self.columnRange.lowerBound), Self.columnRange.upperBound)
            if columns != allowed { columns = allowed }
            UserDefaults.standard.set(columns, forKey: "pictureColumns")
        }
    }
    @Published private(set) var matches: [Match] = []
    @Published private(set) var selected = 0
    @Published private(set) var message: String?
    @Published private(set) var busy = false

    /// Completions of the filter at the cursor, and the chosen one. There is
    /// none while the typed text may just be a word.
    @Published private(set) var suggestions: [Suggestion] = []
    @Published private(set) var suggested: Int?
    private var completion: Completion?
    /// Whether what is typed is one of the suggestions.
    private var typedOut = false
    private var names: [String: [String]] = [:]
    /// The cursor in the search field, in UTF-16 units.
    var cursor: () -> Int? = { nil }
    var moveCursor: (Int) -> Void = { _ in }

    let server: Server
    var close: () -> Void = {}
    var editSources: () -> Void = {}
    private var searching: Task<Void, Never>?

    let preview: Preview
    let pictures: Pictures

    init(server: Server) {
        self.server = server
        preview = Preview(server: server)
        pictures = Pictures(server: server)
    }

    var current: Match? { matches.indices.contains(selected) ? matches[selected] : nil }

    private func search() {
        searching?.cancel()
        let (query, inNames) = (query.trimmingCharacters(in: .whitespaces), inNames)
        guard !query.isEmpty else { return show([], nil) }
        busy = true
        searching = Task {
            do {
                // Wait for the next key.
                try await Task.sleep(for: .milliseconds(150))
                let found = try await server.find(query, inNames: inNames)
                if !Task.isCancelled { show(found, found.isEmpty ? "Nothing found" : nil) }
            } catch {
                if !Task.isCancelled { show([], server.explain(error)) }
            }
        }
    }

    /// Reads the names to complete again; the window calls this when it opens.
    func loadNames() {
        names = [:]
        Task {
            async let tags = server.values("tags"), links = server.values("links")
            async let attributes = server.values("attributes"), sources = server.dataSources()
            let found = await ["#": tags, "@": links, "in": (try? sources)?.sources.map(\.name) ?? [],
                               ":": Completion.fileTimes + attributes.filter { !Completion.fileTimes.contains($0) }]
            names.merge(found) { _, new in new }
            suggest()
        }
    }

    private func suggest() {
        let end = (query as NSString).length
        completion = Completion(query: query, cursor: min(cursor() ?? end, end), attributes: names[":"] ?? [])
        guard let completion else { return closeSuggestions() }
        // Mail, for example, is only searched with `in:`.
        let sources = Completion.sources(in: query)
        let list = switch completion.kind {
        case .tag: "#"
        case .note: "@"
        case .source: "in"
        case .name: ":"
        case .value(let name): "\(name):\(sources ?? "")"
        }
        if case .value(let name) = completion.kind, names[list] == nil,
           !Completion.fileTimes.contains(name) {
            closeSuggestions()
            names[list] = []
            Task {
                names[list] = await server.values("attribute-values", ["key": name, "sources": sources].compactMapValues { $0 })
                suggest()
            }
            return
        }
        suggestions = completion.suggestions(from: names[list] ?? [])
        typedOut = suggestions.contains(where: isTyped)
        if typedOut, suggestions.count == 1 { suggestions = [] }
        suggested = suggestions.isEmpty || completion.kind == .name(sure: false) ? nil : 0
    }

    private func isTyped(_ suggestion: Suggestion) -> Bool {
        let text = completion?.kind == .note ? suggestion.label : suggestion.text
        return text.caseInsensitiveCompare(completion?.typed ?? "") == .orderedSame
    }

    func closeSuggestions() {
        suggestions = []
        suggested = nil
    }

    func moveSuggestion(_ step: Int) {
        let count = suggestions.count
        suggested = suggested.map { ($0 + step + count) % count } ?? (step > 0 ? 0 : count - 1)
    }

    func accept(_ index: Int) {
        guard let completion, suggestions.indices.contains(index) else { return }
        let text = suggestions[index].text
        var range = completion.range
        var isName = false
        if case .name = completion.kind { isName = true }
        // [[note]] replaces the @ too.
        if completion.kind == .note { range = NSRange(location: range.location - 1, length: range.length + 1) }
        let rest = (query as NSString).substring(from: range.upperBound)
        // The values of an attribute are offered next.
        let inserted = isName || rest.hasPrefix(" ") ? text : text + " "
        let end = range.location + (inserted as NSString).length
        let read = cursor
        cursor = { end }
        query = (query as NSString).replacingCharacters(in: range, with: inserted)
        cursor = read
        if !isName { closeSuggestions() }
        moveCursor(end)
    }

    /// Tab completes a filter, otherwise it switches what is searched. False if
    /// there is nothing to complete the filter with.
    func tab() -> Bool {
        if suggestions.isEmpty { suggest() }
        if !suggestions.isEmpty {
            accept(suggested ?? 0)
        } else if completion != nil, !typedOut {
            return false
        } else {
            inNames.toggle()
        }
        return true
    }

    /// Return takes a suggestion, unless it is typed already.
    func enter() {
        if let suggested, !typedOut { return accept(suggested) }
        closeSuggestions()
        open()
    }

    private func show(_ found: [Match], _ text: String?) {
        busy = false
        matches = found
        message = text
        select(0)
    }

    func select(_ index: Int) {
        selected = max(0, min(index, matches.count - 1))
        preview.show(current, query: query)
    }

    /// Whether the left and right arrow keys select a result.
    var hasColumns: Bool { inPictures && !matches.isEmpty && suggestions.isEmpty }

    func moveRow(_ step: Int) {
        let columns = inPictures ? columns : 1
        let next = selected + step * columns
        // The last row may be shorter.
        if next >= 0, next / columns <= (matches.count - 1) / columns { select(next) }
    }

    func open() { ask { Match.isDocument($0) ? "open" : "edit" } }
    func reveal() { ask { _ in "reveal" } }

    private func ask(to action: @escaping (String) -> String) {
        Task {
            // Not a result of the previous search.
            await searching?.value
            guard let match = current else { return }
            let file = preview.followed ?? match.filename
            let line = preview.followed == nil ? match.hits.first?.line ?? 1 : 1
            do {
                try await server.ask(to: action(file), file, line: line)
                close()
            } catch { message = server.explain(error) }
        }
    }

    /// `text` with the typed words in bold; filters are no words.
    func marked(_ text: String) -> AttributedString {
        var result = AttributedString(text)
        for word in query.split(separator: " ") where word.count > 1 && !word.contains(where: { "#@:[".contains($0) }) {
            var rest = result.startIndex..<result.endIndex
            while let found = result[rest].range(of: word, options: [.caseInsensitive, .diacriticInsensitive]) {
                result[found].inlinePresentationIntent = .stronglyEmphasized
                result[found].foregroundColor = .accentColor
                rest = found.upperBound..<result.endIndex
            }
        }
        return result
    }
}

struct SearchView: View {
    static let size = NSSize(width: 980, height: 620)
    static let resultsWidth: CGFloat = 430
    @ObservedObject var search: Search
    @FocusState private var typing: Bool

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                TextField(search.inNames ? "Search file names" : "Search notes", text: $search.query)
                    .textFieldStyle(.plain)
                    .focused($typing)
                if search.busy { ProgressView().controlSize(.small) }
                Text(search.inNames ? "Names" : "Content")
                    .font(.callout).foregroundStyle(.secondary)
                Button { search.inPictures.toggle() } label: {
                    Image(systemName: search.inPictures ? "list.bullet" : "square.grid.3x2")
                }
                .buttonStyle(.plain).font(.callout).foregroundStyle(.secondary)
                .help(search.inPictures ? "List (⌘P)" : "Pictures (⌘P)")
                Button(action: search.editSources) { Image(systemName: "gearshape") }
                    .buttonStyle(.plain).font(.callout).foregroundStyle(.secondary)
                    .help("Data sources (⌘,)")
            }
            .font(.system(size: 24, weight: .light))
            .padding(.horizontal, 18)
            .frame(height: 62)
            Divider()
            HStack(spacing: 0) {
                results
                Divider()
                PreviewView(preview: search.preview)
            }
            Divider()
            HStack(spacing: 18) {
                if let message = search.message, !search.matches.isEmpty {
                    Text(message).foregroundStyle(.red).lineLimit(1)
                }
                Spacer()
                if search.inPictures {
                    // To the right is larger.
                    let sizes = Search.columnRange
                    Slider(value: Binding(get: { Double(sizes.upperBound + 1 - search.columns) },
                                          set: { search.columns = sizes.upperBound + 1 - Int($0.rounded()) }),
                           in: 1...Double(sizes.upperBound), step: 1)
                        .controlSize(.mini).frame(width: 90).focusable(false)
                        .help("Size of the pictures (⌘+ ⌘−)")
                        .accessibilityLabel("Size of the pictures")
                }
                Text("↩ Open")
                Text("⌘↩ Show in Finder")
                Text(search.suggestions.isEmpty ? "⇥ Content or names" : "⇥ Complete")
            }
            .font(.caption).foregroundStyle(.secondary)
            .padding(.horizontal, 18)
            .frame(height: 30)
        }
        .frame(width: Self.size.width, height: Self.size.height)
        .background(.regularMaterial)
        .overlay(alignment: .topLeading) { suggestionList.offset(x: 46, y: 58) }
        .clipShape(RoundedRectangle(cornerRadius: 14))
        .onAppear { typing = true }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didBecomeKeyNotification)) { _ in typing = true }
    }

    @ViewBuilder private var suggestionList: some View {
        if !search.suggestions.isEmpty {
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(Array(search.suggestions.enumerated()), id: \.offset) { index, suggestion in
                            HStack {
                                Text(suggestion.label)
                                Spacer()
                                Text(suggestion.detail).foregroundStyle(.secondary)
                            }
                            .lineLimit(1)
                            .padding(.horizontal, 10)
                            .frame(height: 26)
                            .background(index == search.suggested ? Color.accentColor.opacity(0.22) : .clear,
                                        in: RoundedRectangle(cornerRadius: 5))
                            .contentShape(Rectangle())
                            .onTapGesture { search.accept(index) }
                        }
                    }
                    .padding(5)
                }
                .onChange(of: search.suggested) { _, index in if let index { scroll.scrollTo(index) } }
            }
            .frame(width: 380, height: min(CGFloat(search.suggestions.count), 9) * 26 + 10)
            .background(RoundedRectangle(cornerRadius: 8).fill(Color(nsColor: .windowBackgroundColor)).shadow(radius: 8, y: 3))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color(nsColor: .separatorColor)))
        }
    }

    private var results: some View {
        ScrollViewReader { scroll in
            ScrollView {
                Group {
                    if search.matches.isEmpty {
                        Text(search.message ?? "Words, #tag, @note, in:jira, modified:<7d")
                            .foregroundStyle(.secondary).padding(.top, 40)
                    } else if search.inPictures {
                        LazyVGrid(columns: Array(repeating: GridItem(spacing: 2), count: search.columns), spacing: 2) {
                            items { match, selected in picture(match, selected: selected) }
                        }
                    } else {
                        LazyVStack(spacing: 2) { items { match, selected in row(match, selected: selected) } }
                    }
                }
                .padding(8)
            }
            .onChange(of: search.selected) { _, index in
                if search.matches.indices.contains(index) { scroll.scrollTo(search.matches[index].id) }
            }
            .onChange(of: search.inPictures) { if let match = search.current { scroll.scrollTo(match.id) } }
            .onChange(of: search.columns) { if let match = search.current { scroll.scrollTo(match.id) } }
        }
        .frame(width: Self.resultsWidth)
    }

    private func items(@ViewBuilder _ item: @escaping (Match, Bool) -> some View) -> some View {
        ForEach(Array(search.matches.enumerated()), id: \.element.id) { index, match in
            item(match, index == search.selected)
                .onTapGesture(count: 2) { search.select(index); search.open() }
                .simultaneousGesture(TapGesture().onEnded { search.select(index) })
        }
    }

    private func picture(_ match: Match, selected: Bool) -> some View {
        // Without the spaces around and between them, and a scroll bar.
        let width = (Self.resultsWidth - 32) / CGFloat(search.columns) - 14
        return PictureView(match: match, pictures: search.pictures, width: width.rounded(.down))
            .padding(6)
            .frame(maxWidth: .infinity)
            .background(selected ? Color.accentColor.opacity(0.35) : .clear, in: RoundedRectangle(cornerRadius: 7))
            .contentShape(Rectangle())
    }

    private func row(_ match: Match, selected: Bool) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(search.marked(match.title)).fontWeight(.medium)
                Spacer()
                Text(match.updated.map { Date(timeIntervalSince1970: $0).formatted(date: .numeric, time: .omitted) } ?? "")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Text(match.hits.first.map { search.marked($0.content.split(whereSeparator: \.isWhitespace).joined(separator: " ")) }
                ?? AttributedString(match.filename))
                .font(.callout).foregroundStyle(.secondary)
        }
        .lineLimit(1)
        .padding(.horizontal, 10).padding(.vertical, 7)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(selected ? Color.accentColor.opacity(0.22) : .clear, in: RoundedRectangle(cornerRadius: 7))
        .contentShape(Rectangle())
    }
}
