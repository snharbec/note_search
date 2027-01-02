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
        loaded.totalCostLimit = 200_000_000 // bytes
    }

    /// The picture if it is there already.
    func known(_ match: Match, pixels: Int) -> NSImage? { loaded.object(forKey: key(match, pixels)) }

    /// `pixels` is the longer side.
    func load(_ match: Match, pixels: Int) async -> NSImage? {
        if let image = known(match, pixels: pixels) { return image }
        var request = server.request("api/preview", ["filename": match.filename])
        // The first pages of Office files take a while.
        request.timeoutInterval = 60
        guard let (data, response) = try? await session.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200,
              let image = await Task.detached(operation: { Self.small(data, pixels) }).value else { return nil }
        let picture = NSImage(cgImage: image, size: .zero)
        loaded.setObject(picture, forKey: key(match, pixels), cost: image.bytesPerRow * image.height)
        return picture
    }

    private func key(_ match: Match, _ pixels: Int) -> NSString {
        "\(pixels) \(match.updated ?? 0) \(match.filename)" as NSString
    }

    /// Photos would need a lot of memory in full size.
    nonisolated private static func small(_ data: Data, _ pixels: Int) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        return CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: pixels,
        ] as CFDictionary)
    }
}

struct PictureView: View {
    let match: Match
    let pictures: Pictures
    let width: CGFloat
    @State private var image: NSImage?
    @State private var failed = false

    private var size: CGSize { CGSize(width: width, height: (width * 1.3).rounded()) }
    /// The pages are laid out for a width of 122.
    private var scale: CGFloat { width / 122 }
    private var pixels: Int { width > 150 ? 1200 : 400 }

    var body: some View {
        Group {
            if let image = pictures.known(match, pixels: pixels) ?? image {
                Image(nsImage: image).resizable().scaledToFit()
                    .background(.white)
                    .border(Color(nsColor: .separatorColor))
            } else if match.preview, !failed {
                ProgressView().controlSize(.small)
            } else {
                Group { if let mail = match.mail { page(mail) } else { page } }
                    .foregroundStyle(.black.opacity(0.8))
                    .padding(8 * scale)
                    .frame(width: size.width, height: size.height, alignment: .topLeading)
                    .background(.white)
                    .clipped()
                    .border(Color(nsColor: .separatorColor))
            }
        }
        .frame(width: size.width, height: size.height)
        .help("\(match.title)\n\(match.filename)")
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(match.title)
        .task(id: pixels) {
            guard match.preview else { return }
            let loaded = await pictures.load(match, pixels: pixels)
            if Task.isCancelled { return }
            image = loaded ?? image
            failed = image == nil
        }
    }

    private var start: String { (match.start ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }

    private var page: some View {
        VStack(alignment: .leading, spacing: 5 * scale) {
            Text(match.title).font(.system(size: 10 * scale, weight: .semibold)).lineLimit(3)
            Text(start).font(.system(size: 6 * scale, design: match.type == "code" ? .monospaced : .default))
        }
    }

    /// Subject, people and date, then the message.
    private func page(_ mail: Mail) -> some View {
        VStack(alignment: .leading, spacing: 5 * scale) {
            Text(match.title).font(.system(size: 8 * scale, weight: .semibold)).lineLimit(2)
            HStack(spacing: 4 * scale) {
                Text(mail.from.first { $0.isLetter || $0.isNumber }.map { $0.uppercased() } ?? "?")
                    .font(.system(size: 7 * scale, weight: .medium)).foregroundStyle(.white)
                    .frame(width: 14 * scale, height: 14 * scale)
                    .background(Color(red: 0.09, green: 0.37, blue: 0.55), in: Circle())
                VStack(alignment: .leading, spacing: 0) {
                    Text(mail.from).font(.system(size: 6 * scale, weight: .semibold))
                    if !mail.to.isEmpty { Text("To: \(mail.to)") }
                    Text(match.updated.map {
                        Date(timeIntervalSince1970: $0).formatted(date: .abbreviated, time: .shortened)
                    } ?? "")
                }
                .font(.system(size: 5 * scale)).lineLimit(1)
            }
            if !mail.attachments.isEmpty {
                Text("📎 \(mail.attachments)").font(.system(size: 5 * scale)).lineLimit(1)
            }
            Rectangle().fill(.black.opacity(0.15)).frame(height: 1)
            Text(start).font(.system(size: 5.5 * scale))
        }
    }
}
