// The window with the data sources: lists them and adds new ones.

import AppKit
import SwiftUI

@MainActor
final class Sources: ObservableObject {
    @Published private(set) var list: [DataSource] = []
    @Published private(set) var canEdit = false
    @Published private(set) var message: String?
    @Published private(set) var saving = false
    @Published var name = ""
    @Published var directory = ""

    let server: Server
    /// Whether the window is open.
    var isOpen: () -> Bool = { false }
    private var loading: Task<Void, Never>?

    init(server: Server) { self.server = server }

    private var entry: DataSource.Entry {
        DataSource.Entry(name: name.trimmingCharacters(in: .whitespaces),
                         dir: directory.trimmingCharacters(in: .whitespaces), code: false)
    }
    var canAdd: Bool { !saving && !entry.name.isEmpty && !entry.dir.isEmpty }

    /// Reads the sources, again while one is imported and the window is open.
    func load() {
        loading?.cancel()
        message = nil
        loading = Task {
            do {
                repeat {
                    let found = try await server.dataSources()
                    if Task.isCancelled { return }
                    list = found.sources
                    canEdit = found.canEdit
                    guard list.contains(where: { $0.status?.hasPrefix("Importing") == true }) else { return }
                    try await Task.sleep(for: .seconds(2))
                } while isOpen()
            } catch {
                if !Task.isCancelled { message = server.explain(error) }
            }
        }
    }

    func add() {
        guard canAdd else { return }
        let entry = entry
        saving = true
        message = nil
        Task {
            defer { saving = false }
            do {
                // Another program may have changed them since they were shown,
                // and the server replaces all sources by those it is sent.
                let keep = try await server.dataSources().sources.filter(\.editable).map(\.entry)
                try await server.save(keep + [entry])
                name = ""
                directory = ""
                load()
            } catch { message = server.explain(error) }
        }
    }
}

struct SourcesView: View {
    @ObservedObject var sources: Sources
    @FocusState private var naming: Bool

    var body: some View {
        Form {
            Section {
                ForEach(sources.list, id: \.name) { source in
                    LabeledContent {
                        Text(source.status ?? "\(source.count) \(source.count == 1 ? "file" : "files")")
                    } label: {
                        Text(source.name)
                        Text(source.dir.isEmpty ? "not in the config file" : source.dir)
                    }
                }
            }
            if sources.canEdit {
                Section("Add a Data Source") {
                    TextField("Name", text: $sources.name).focused($naming)
                    HStack {
                        TextField("Directory", text: $sources.directory)
                        Button("Choose…", action: choose)
                    }
                    HStack {
                        Spacer()
                        Button("Add", action: sources.add)
                            .keyboardShortcut(.defaultAction)
                            .disabled(!sources.canAdd)
                    }
                }
                .onAppear { naming = true }
            } else if !sources.list.isEmpty {
                Text("Data sources can only be added on the computer the server runs on.")
            }
            if let message = sources.message { Text(message).foregroundStyle(.red) }
        }
        .formStyle(.grouped)
        .frame(minWidth: 480, minHeight: 360)
    }

    private func choose() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.prompt = "Choose"
        if panel.runModal() == .OK, let url = panel.url { sources.directory = url.path }
    }
}
