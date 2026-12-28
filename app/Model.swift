import AppKit
import SwiftUI

struct Item: Decodable, Identifiable {
    let path: String
    let tech: String
    let level: String
    let bytes: UInt64
    let inactiveDays: Int?
    let rebuild: String
    let notes: [String]
    var id: String { path }
}

struct DockerRow: Decodable {
    let kind: String
    let size: String
    let reclaimable: String
}

struct Report: Decodable {
    let items: [Item]
    let unreadable: Int
    let docker: [DockerRow]
}

struct Status: Decodable {
    let version: String
    let french: Bool
    let alert: Bool
    let total: UInt64
    let free: UInt64
}

struct Outcome: Decodable, Identifiable {
    let id = UUID()
    let path: String
    let status: String
    let bytes: UInt64
    let detail: String
    private enum CodingKeys: String, CodingKey { case path, status, bytes, detail }
}

struct Failure: LocalizedError {
    let errorDescription: String?
}

/// Same units as the command line.
func human(_ bytes: UInt64, french: Bool) -> String {
    let b = Double(bytes)
    let (value, digits, unit): (Double, Int, String) =
        bytes < 1 << 20 ? (b / 1024, 0, "K") : bytes < 1 << 30 ? (b / 1_048_576, 0, "M") : (b / 1_073_741_824, 1, "G")
    return String(format: "%.\(digits)f ", value) + unit + (french ? "o" : "B")
}

/// Every analysis and deletion is done by the bundled command-line program.
@MainActor
final class Model: ObservableObject {
    enum Phase { case idle, scanning, cleaning }

    @Published var phase = Phase.idle
    @Published var items: [Item] = []
    @Published var docker: DockerRow?
    @Published var unreadable = 0
    @Published var scanned = false
    @Published var selection: Set<String> = []
    @Published var cleanDocker = false
    @Published var folder: URL?
    @Published var status: Status?
    @Published var outcomes: [Outcome] = []
    @Published var showResults = false
    @Published var error: String?
    @Published private(set) var french: Bool

    private var process: Process?
    let home = ProcessInfo.processInfo.environment["HOME"] ?? NSHomeDirectory()

    init() {
        french = UserDefaults.standard.object(forKey: "french") as? Bool
            ?? Locale.preferredLanguages.first?.hasPrefix("fr") ?? false
    }

    func choose(french: Bool) {
        self.french = french
        UserDefaults.standard.set(french, forKey: "french")
    }

    func t(_ en: String, _ fr: String) -> String { french ? fr : en }
    func size(_ bytes: UInt64) -> String { human(bytes, french: french) }
    func short(_ path: String) -> String {
        path.hasPrefix(home + "/") ? "~" + path.dropFirst(home.count) : path
    }

    var selected: [Item] { items.filter { selection.contains($0.id) && $0.level != "blocked" } }
    var selectedBytes: UInt64 { selected.reduce(0) { $0 + $1.bytes } }
    var canClean: Bool { phase == .idle && (!selected.isEmpty || cleanDocker) }

    func start() async {
        await refreshStatus()
        // Follow the language of the configuration file until the user picks one here.
        if UserDefaults.standard.object(forKey: "french") == nil, status?.french == true { french = true }
    }

    func refreshStatus() async {
        do { status = try await decode(Status.self, ["status"]) } catch { self.error = error.localizedDescription }
    }

    func scan() async {
        guard phase == .idle else { return }
        phase = .scanning
        do {
            let report = try await decode(Report.self, ["scan", "--json"] + (folder.map { ["--", $0.path] } ?? []))
            items = report.items
            unreadable = report.unreadable
            docker = report.docker.first { $0.kind == "Build Cache" && !$0.reclaimable.hasPrefix("0B") }
            selection = Set(items.filter { $0.level == "safe" }.map(\.id))
            cleanDocker = false
            scanned = true
        } catch is CancellationError {
        } catch { self.error = error.localizedDescription }
        phase = .idle
        await refreshStatus()
    }

    func cancelScan() {
        if phase == .scanning { process?.terminate() }
    }

    func clean() async {
        guard canClean else { return }
        phase = .cleaning
        outcomes = []
        var args = ["clean", "--apply", "--yes", "--json", "--confirm"]
        if cleanDocker { args.append("--docker") }
        for item in selected { args += ["--select", item.path] }
        do {
            let decoder = JSONDecoder()
            try await run(args) { line in
                if let o = try? decoder.decode(Outcome.self, from: Data(line.utf8)) { self.outcomes.append(o) }
            }
        } catch {
            // Individual failures are already listed; report only a run that said nothing.
            if outcomes.isEmpty { self.error = error.localizedDescription }
        }
        phase = .idle
        let removed = Set(outcomes.filter { $0.status == "removed" }.map(\.path))
        items.removeAll { removed.contains($0.path) }
        if removed.contains("Docker") { docker = nil }
        cleanDocker = false
        selection.formIntersection(items.map(\.id))
        showResults = !outcomes.isEmpty
        await refreshStatus()
    }

    func setAlert(_ on: Bool) async {
        do { try await run(["alert", on ? "on" : "off"]) { _ in } } catch { self.error = error.localizedDescription }
        await refreshStatus()
    }

    private func decode<T: Decodable>(_ type: T.Type, _ args: [String]) async throws -> T {
        var text = ""
        try await run(args) { text += $0 + "\n" }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(type, from: Data(text.utf8))
    }

    private func run(_ args: [String], line: (String) -> Void) async throws {
        guard let tool = Bundle.main.url(forResource: "devlighten", withExtension: nil) else {
            throw Failure(errorDescription: t("The app is incomplete: reinstall it.", "Application incomplète : réinstalle-la."))
        }
        let p = Process()
        let (out, err) = (Pipe(), Pipe())
        p.executableURL = tool
        p.arguments = args
        p.environment = ProcessInfo.processInfo.environment.merging(["DEVLIGHTEN_LANG": french ? "fr" : "en"]) { $1 }
        if UserDefaults.standard.object(forKey: "french") == nil && !french { p.environment?["DEVLIGHTEN_LANG"] = nil }
        p.standardInput = FileHandle.nullDevice
        p.standardOutput = out
        p.standardError = err
        let ended = AsyncStream<Void> { c in p.terminationHandler = { _ in c.finish() } }
        try p.run()
        process = p
        for try await l in out.fileHandleForReading.bytes.lines { line(l) }
        let message = String(decoding: err.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        for await _ in ended {}
        process = nil
        if p.terminationReason == .uncaughtSignal { throw CancellationError() }
        if p.terminationStatus != 0 {
            throw Failure(errorDescription: message.isEmpty ? t("Unknown error", "Erreur inconnue") : message)
        }
    }
}
