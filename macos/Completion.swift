// Completes the filter at the cursor, with the same rules as the web page.

import Foundation

struct Suggestion: Equatable {
    /// What replaces the typed part.
    let text: String
    let label: String
    var detail = ""
}

/// The part of a query that can be completed.
struct Completion: Equatable {
    enum Kind: Equatable {
        case tag, note, source
        /// The name of an attribute; `sure` after a colon, otherwise it may be a word.
        case name(sure: Bool)
        case value(of: String)
    }

    let kind: Kind
    let range: NSRange
    let typed: String

    static let fileTimes = ["modified", "created", "updated"]
    static let common = ["modified:": "when it was changed", "created:": "when it was created",
                         "in:": "data source", "type:": "type of file"]

    /// `attributes` are all known names, so that `std::x` stays text.
    init?(query: String, cursor: Int, attributes: [String]) {
        let text = query as NSString
        let space = CharacterSet.whitespaces
        let before = text.rangeOfCharacter(from: space, options: .backwards, range: NSRange(location: 0, length: cursor))
        let after = text.rangeOfCharacter(from: space, range: NSRange(location: cursor, length: text.length - cursor))
        let start = before.location == NSNotFound ? 0 : before.upperBound
        let end = after.location == NSNotFound ? text.length : after.location
        let word = text.substring(with: NSRange(location: start, length: end - start))

        var skip = 0
        if let name = Self.attribute(in: word, attributes + ["in"]) {
            kind = name == "in" ? .source : .value(of: name)
            let word = word as NSString
            skip = max(word.range(of: ":").upperBound,
                       word.contains(",") ? word.range(of: ",", options: .backwards).upperBound : 0)
        } else if word.hasPrefix("#") || word.hasPrefix("@") {
            kind = word.hasPrefix("#") ? .tag : .note
            skip = 1
        } else if word.hasPrefix(":") {
            kind = .name(sure: true)
        } else if word.count > 1, Self.common.keys.contains(where: { $0.hasPrefix(word) }) {
            kind = .name(sure: false)
        } else {
            return nil
        }
        range = NSRange(location: start + skip, length: end - start - skip)
        typed = text.substring(with: range)
    }

    /// The sources typed with `in:`, separated by commas; nil if there are none.
    static func sources(in query: String) -> String? {
        let found = query.matches(of: /(?:^|\s)in:(\S+)/).map { String($0.1) }
        return found.isEmpty ? nil : found.joined(separator: ",")
    }

    private static func attribute(in word: String, _ names: [String]) -> String? {
        guard let match = word.wholeMatch(of: /([^:"]+):(?![:\/]).*/) else { return nil }
        return names.first { $0.caseInsensitiveCompare(String(match.1)) == .orderedSame }
    }

    /// `values` are the tags, notes, sources, names or values to choose from.
    func suggestions(from values: [String]) -> [Suggestion] {
        switch kind {
        case .tag:
            return matching(values).map { Suggestion(text: $0, label: "#\($0)") }
        case .note:
            // Only names of notes, not web addresses, places in a page or code.
            return matching(values.filter { $0.contains(/^[\p{L}\p{N}]/) && !$0.contains(/^\w+:/) })
                .map { Suggestion(text: "[[\($0)]]", label: $0) }
        case .source:
            return matching(values).map { Suggestion(text: $0, label: $0) }
        case .name(let sure):
            let names = sure ? values.filter { $0.contains(/^[\p{L}_][\p{L}\p{N}_.\-]*$/) }.map { $0 + ":" }
                : Self.common.keys.sorted()
            return matching(names, sure ? String(typed.dropFirst()) : typed)
                .map { Suggestion(text: $0, label: $0, detail: Self.common[$0] ?? "") }
        case .value(let name):
            let dates = values.filter { $0.contains(/^\d{4}-\d\d-\d\d/) }.count
            if Self.fileTimes.contains(name) || dates * 2 > values.count { return times }
            // A space or comma would end the value.
            return matching(values.filter { $0.count <= 60 && !$0.contains(/[,#()"]/) }
                .map { $0.replacing(/\s+/, with: "_") }).map { Suggestion(text: $0, label: $0) }
        }
    }

    private var times: [Suggestion] {
        if let number = typed.wholeMatch(of: /([<>]=?)?(\d{1,3})/) {
            let older = number.1?.hasPrefix(">") == true
            return [("d", "days"), ("w", "weeks"), ("m", "months"), ("y", "years"), ("h", "hours")].map {
                Suggestion(text: typed + $0.0, label: typed + $0.0,
                           detail: older ? "more than \(number.2) \($0.1) ago" : "in the last \(number.2) \($0.1)")
            }
        }
        let all = [("<1d", "in the last 24 hours"), ("<7d", "in the last 7 days"), ("<1m", "in the last month"),
                   ("<1y", "in the last year"), ("today", ""), ("yesterday", ""), ("this_week", "since Monday"),
                   ("last_week", ""), ("this_month", ""), ("last_month", ""), ("last_year", ""),
                   (">1y", "more than a year ago")]
        return all.filter { $0.0.hasPrefix(typed.lowercased()) }.map { Suggestion(text: $0.0, label: $0.0, detail: $0.1) }
    }

    /// Values that start with what was typed, then those with a word that does.
    /// Spaces and underscores are the same.
    private func matching(_ values: [String], _ typed: String? = nil) -> [String] {
        let plain = { (text: String) in text.lowercased().replacingOccurrences(of: "_", with: " ") }
        let wanted = plain(typed ?? self.typed)
        if wanted.isEmpty { return values }
        var first: [String] = [], second: [String] = []
        for value in values {
            let text = plain(value)
            guard let found = text.range(of: wanted) else { continue }
            if found.lowerBound == text.startIndex {
                first.append(value)
            } else if !text[text.index(before: found.lowerBound)].isLetter,
                      !text[text.index(before: found.lowerBound)].isNumber {
                second.append(value)
            }
        }
        return first + second
    }
}
