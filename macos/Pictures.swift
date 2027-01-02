// A result as a picture: documents and images with their first page, other
// files with the start of their text.

import ImageIO
import SwiftUI

@MainActor
final class Pictures {
    /// Not the one of the searches, which would wait for slow pictures.
    private let session = URLSession(configuration: .ephemeral)
    private let loaded = NSCache<NSString, NSImage>()
    private let server: Server

    init(server: Server) {
        self.server = server
        loaded.countLimit = 300
    }

    /// The picture if it is there already.
    func known(_ match: Match) -> NSImage? { loaded.object(forKey: key(match)) }

    func load(_ match: Match) async -> NSImage? {
        if let image = known(match) { return image }
        var request = server.request("api/preview", ["filename": match.filename])
        // The first pages of Office files take a while.
        request.timeoutInterval = 60
        guard let (data, response) = try? await session.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200,
              let image = await Task.detached(operation: { Self.small(data) }).value else { return nil }
        let picture = NSImage(cgImage: image, size: .zero)
        loaded.setObject(picture, forKey: key(match))
        return picture
    }

    private func key(_ match: Match) -> NSString { "\(match.updated ?? 0) \(match.filename)" as NSString }

    /// Photos would need a lot of memory in full size.
    nonisolated private static func small(_ data: Data) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        return CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: 400,
        ] as CFDictionary)
    }
}

struct PictureView: View {
    static let size = CGSize(width: 122, height: 158)
    let match: Match
    let pictures: Pictures
    @State private var image: NSImage?
    @State private var failed = false

    var body: some View {
        Group {
            if let image = image ?? pictures.known(match) {
                Image(nsImage: image).resizable().scaledToFit()
                    .background(.white)
                    .border(Color(nsColor: .separatorColor))
            } else if match.preview, !failed {
                ProgressView().controlSize(.small)
            } else {
                page
            }
        }
        .frame(width: Self.size.width, height: Self.size.height)
        .help("\(match.title)\n\(match.filename)")
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(match.title)
        .task {
            guard match.preview else { return }
            image = await pictures.load(match)
            failed = image == nil && !Task.isCancelled
        }
    }

    private var page: some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(match.title).font(.system(size: 10, weight: .semibold)).lineLimit(3)
            Text((match.start ?? "").trimmingCharacters(in: .whitespacesAndNewlines))
                .font(.system(size: 6, design: match.type == "code" ? .monospaced : .default))
        }
        .foregroundStyle(.black.opacity(0.8))
        .padding(8)
        .frame(width: Self.size.width, height: Self.size.height, alignment: .topLeading)
        .background(.white)
        .clipped()
        .border(Color(nsColor: .separatorColor))
    }
}
