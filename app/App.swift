import AppKit
import SwiftUI

final class AppDelegate: NSObject, NSApplicationDelegate {
    weak var model: Model?

    func applicationShouldTerminateAfterLastWindowClosed(_ app: NSApplication) -> Bool { true }

    func applicationShouldTerminate(_ app: NSApplication) -> NSApplication.TerminateReply {
        guard let model, model.phase == .cleaning else {
            model?.cancelScan()
            return .terminateNow
        }
        let alert = NSAlert()
        alert.messageText = model.t("Cleaning in progress", "Nettoyage en cours")
        alert.informativeText = model.t("Wait until it is finished before quitting.", "Attends la fin avant de quitter.")
        alert.runModal()
        return .terminateCancel
    }
}

@main
struct DevLightenApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @StateObject private var model = Model()

    var body: some Scene {
        Window("DevLighten", id: "main") {
            ContentView()
                .environmentObject(model)
                .frame(minWidth: 760, minHeight: 480)
                .task {
                    delegate.model = model
                    await model.start()
                    #if DEBUG
                    await selfTest(model)
                    #endif
                }
        }
        .defaultSize(width: 920, height: 640)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button(model.t("Analyse", "Analyser")) { Task { await model.scan() } }
                    .keyboardShortcut("r").disabled(model.phase != .idle)
            }
            CommandMenu(model.t("Options", "Options")) {
                Toggle(model.t("Weekly alert (never deletes)", "Alerte hebdomadaire (ne supprime rien)"), isOn: Binding(
                    get: { model.status?.alert ?? false },
                    set: { on in Task { await model.setAlert(on) } }
                ))
                Picker(model.t("Language", "Langue"), selection: Binding(get: { model.french }, set: model.choose)) {
                    Text("English").tag(false)
                    Text("Français").tag(true)
                }
            }
        }
    }
}

struct ContentView: View {
    @EnvironmentObject var model: Model
    @State private var confirming = false

    var body: some View {
        VStack(spacing: 0) {
            Header()
            Divider()
            if !model.scanned || model.phase == .scanning { Welcome() } else { ItemList() }
            Divider()
            footer
        }
        .confirmationDialog(
            model.t("Permanently delete \(count) item(s)?", "Supprimer définitivement \(count) élément(s) ?"),
            isPresented: $confirming
        ) {
            Button(model.t("Delete", "Supprimer"), role: .destructive) { Task { await model.clean() } }
            Button(model.t("Cancel", "Annuler"), role: .cancel) {}
        } message: {
            Text(model.t(
                "They do not go to the Trash. You will have to rebuild or reinstall them when you need them again.",
                "Ils ne vont pas dans la Corbeille. Il faudra les recréer ou les réinstaller quand tu en auras besoin."
            ))
        }
        .sheet(isPresented: $model.showResults) { Results() }
        .alert(model.t("Something went wrong", "Un problème est survenu"), isPresented: Binding(
            get: { model.error != nil }, set: { if !$0 { model.error = nil } }
        )) {} message: { Text(model.error ?? "") }
    }

    private var count: Int { model.selected.count + (model.cleanDocker ? 1 : 0) }

    private var footer: some View {
        HStack {
            if model.phase == .cleaning {
                ProgressView().controlSize(.small)
                Text(model.t("Cleaning…", "Nettoyage…"))
            } else if model.scanned {
                Text(model.t("\(count) selected", "\(count) sélectionné(s)")).foregroundStyle(.secondary)
                Text(model.size(model.selectedBytes)).bold().monospacedDigit()
                if model.cleanDocker { Text("+ Docker").bold() }
            }
            Spacer()
            Button(model.t("Delete…", "Supprimer…")) { confirming = true }
                .buttonStyle(.borderedProminent)
                .disabled(!model.canClean)
        }
        .padding(12)
    }
}

struct Header: View {
    @EnvironmentObject var model: Model

    var body: some View {
        HStack(spacing: 16) {
            if let s = model.status, s.total > 0 {
                VStack(alignment: .leading, spacing: 4) {
                    Text(model.t("\(model.size(s.free)) free of \(model.size(s.total))",
                                 "\(model.size(s.free)) libres sur \(model.size(s.total))")).font(.headline)
                    ProgressView(value: Double(s.total - min(s.free, s.total)), total: Double(s.total))
                        .tint(s.free < s.total / 10 ? .red : .accentColor)
                        .accessibilityLabel(model.t("Disk usage", "Occupation du disque"))
                }
                .frame(maxWidth: 320)
            }
            Spacer()
            Menu {
                Button(model.t("Whole home folder", "Tout le dossier personnel")) { model.folder = nil }
                Button(model.t("Choose a folder…", "Choisir un dossier…"), action: choose)
            } label: {
                Label(model.folder?.lastPathComponent ?? model.t("Home folder", "Dossier personnel"), systemImage: "folder")
            }
            .fixedSize()
            .disabled(model.phase != .idle)
            if model.phase == .scanning {
                Button(model.t("Stop", "Arrêter")) { model.cancelScan() }
            } else {
                Button(model.t("Analyse", "Analyser")) { Task { await model.scan() } }.disabled(model.phase != .idle)
            }
        }
        .padding(12)
    }

    private func choose() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        if panel.runModal() == .OK { model.folder = panel.url }
    }
}

struct Welcome: View {
    @EnvironmentObject var model: Model

    var body: some View {
        VStack(spacing: 14) {
            if model.phase == .scanning {
                ProgressView()
                Text(model.t("Analysing your projects…", "Analyse de tes projets…")).font(.title3)
            } else {
                Image(systemName: "externaldrive").font(.system(size: 44)).foregroundStyle(.secondary)
                Text(model.t("Find what your projects waste", "Trouve ce que tes projets gaspillent")).font(.title2)
                Text(model.t("The analysis deletes nothing. macOS may ask for access to some folders.",
                             "L'analyse ne supprime rien. macOS peut demander l'accès à certains dossiers."))
                    .foregroundStyle(.secondary)
                Button(model.t("Analyse", "Analyser")) { Task { await model.scan() } }
                    .buttonStyle(.borderedProminent).controlSize(.large)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct ItemList: View {
    @EnvironmentObject var model: Model

    var body: some View {
        List {
            group("safe", model.t("Safe: rebuilt automatically", "Sans risque : se recrée tout seul"), .green)
            if let d = model.docker {
                Section {
                    Toggle(isOn: $model.cleanDocker) {
                        HStack {
                            VStack(alignment: .leading) {
                                Text(model.t("Docker build cache", "Cache de build Docker"))
                                Text(model.t("Images, containers and databases are not touched",
                                             "Les images, conteneurs et bases ne sont pas touchés"))
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                            Spacer()
                            Text(d.reclaimable).monospacedDigit()
                        }
                    }
                } header: { Text("Docker") }
            }
            group("confirm", model.t("To confirm: must be reinstalled or checked", "À confirmer : à réinstaller ou à vérifier"), .orange)
            group("blocked", model.t("Blocked: DevLighten will not touch it", "Bloqué : DevLighten n'y touchera pas"), .red)
            if model.items.isEmpty && model.docker == nil {
                Text(model.t("Nothing to clean.", "Rien à nettoyer.")).foregroundStyle(.secondary)
            }
            if model.unreadable > 0 {
                Text(model.t("\(model.unreadable) folder(s) could not be read: totals may be too low.",
                             "\(model.unreadable) dossier(s) illisible(s) : totaux peut-être sous-estimés."))
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
        .disabled(model.phase == .cleaning)
    }

    @ViewBuilder private func group(_ level: String, _ title: String, _ color: Color) -> some View {
        let items = model.items.filter { $0.level == level }
        if !items.isEmpty {
            Section {
                ForEach(items) { Row(item: $0) }
            } header: {
                HStack {
                    Circle().fill(color).frame(width: 8, height: 8).accessibilityHidden(true)
                    Text(title)
                    Spacer()
                    if level != "blocked" {
                        let ids = Set(items.map(\.id))
                        let all = ids.isSubset(of: model.selection)
                        Button(all ? model.t("None", "Aucun") : model.t("All", "Tous")) {
                            if all { model.selection.subtract(ids) } else { model.selection.formUnion(ids) }
                        }
                        .buttonStyle(.link)
                    }
                    Text(model.size(items.reduce(0) { $0 + $1.bytes })).monospacedDigit()
                }
            }
        }
    }
}

struct Row: View {
    @EnvironmentObject var model: Model
    let item: Item

    var body: some View {
        HStack {
            if item.level == "blocked" {
                Image(systemName: "lock").foregroundStyle(.secondary).frame(width: 16).accessibilityHidden(true)
                content
            } else {
                Toggle(isOn: Binding(
                    get: { model.selection.contains(item.id) },
                    set: { if $0 { model.selection.insert(item.id) } else { model.selection.remove(item.id) } }
                )) { content }
            }
        }
        .contextMenu {
            Button(model.t("Show in Finder", "Afficher dans le Finder")) {
                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: item.path)])
            }
        }
    }

    private var details: String {
        var parts = item.notes
        if item.rebuild != "auto" { parts.append(model.t("to restore: ", "pour recréer : ") + item.rebuild) }
        if let d = item.inactiveDays, d > 0 { parts.append(model.t("untouched for \(d) d", "inactif depuis \(d) j")) }
        return parts.joined(separator: " · ")
    }

    private var content: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(model.short(item.path)).lineLimit(1).truncationMode(.middle).help(item.path)
                if !details.isEmpty { Text(details).font(.caption).foregroundStyle(.secondary).lineLimit(2) }
            }
            Spacer()
            Text(item.tech).font(.caption).foregroundStyle(.secondary)
            Text(model.size(item.bytes)).monospacedDigit().frame(width: 72, alignment: .trailing)
        }
    }
}

struct Results: View {
    @EnvironmentObject var model: Model

    var body: some View {
        let removed = model.outcomes.reduce(0) { $0 + $1.bytes }
        VStack(alignment: .leading, spacing: 12) {
            Text(model.t("\(model.size(removed)) deleted", "\(model.size(removed)) supprimés")).font(.title2)
            List(model.outcomes) { o in
                HStack {
                    Image(systemName: o.status == "removed" ? "checkmark.circle" : o.status == "skipped" ? "minus.circle" : "xmark.circle")
                        .foregroundStyle(o.status == "removed" ? .green : o.status == "skipped" ? .orange : .red)
                        .accessibilityLabel(label(o.status))
                    VStack(alignment: .leading) {
                        Text(model.short(o.path)).lineLimit(1).truncationMode(.middle)
                        if !o.detail.isEmpty { Text(o.detail).font(.caption).foregroundStyle(.secondary) }
                    }
                    Spacer()
                    Text(o.bytes > 0 ? model.size(o.bytes) : label(o.status)).monospacedDigit()
                }
            }
            HStack {
                Spacer()
                Button("OK") { model.showResults = false }.keyboardShortcut(.defaultAction)
            }
        }
        .padding(16)
        .frame(width: 620, height: 380)
    }

    private func label(_ status: String) -> String {
        switch status {
        case "removed": model.t("deleted", "supprimé")
        case "skipped": model.t("skipped", "ignoré")
        default: model.t("incomplete", "incomplet")
        }
    }
}

#if DEBUG
/// Drives the real window and saves pictures of it. Not compiled in the released app.
@MainActor func selfTest(_ model: Model) async {
    guard let dir = ProcessInfo.processInfo.environment["DEVLIGHTEN_SELF_TEST"] else { return }
    func picture(_ name: String) async {
        try? await Task.sleep(for: .seconds(1.2))
        let window = NSApp.windows.first { $0.isVisible && $0.attachedSheet != nil }?.attachedSheet
            ?? NSApp.windows.first { $0.isVisible && $0.contentView != nil }
        guard let view = window?.contentView, let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        view.cacheDisplay(in: view.bounds, to: rep)
        // The window background is not part of the view: draw it underneath.
        let image = NSImage(size: view.bounds.size)
        image.lockFocus()
        view.effectiveAppearance.performAsCurrentDrawingAppearance { NSColor.windowBackgroundColor.setFill() }
        view.bounds.fill()
        rep.draw(in: view.bounds)
        image.unlockFocus()
        try? image.tiffRepresentation.flatMap(NSBitmapImageRep.init)?.representation(using: .png, properties: [:])?
            .write(to: URL(fileURLWithPath: "\(dir)/\(name).png"))
    }
    if let look = ProcessInfo.processInfo.environment["DEVLIGHTEN_LOOK"] {
        NSApp.appearance = NSAppearance(named: look == "dark" ? .darkAqua : .aqua)
    }
    await picture("1-welcome")
    await model.scan()
    await picture("2-list")
    print("items", model.items.map { "\($0.level):\(model.short($0.path))" })
    print("selected", model.selected.map { model.short($0.path) })
    await model.clean()
    await picture("3-results")
    print("outcomes", model.outcomes.map { "\($0.status):\(model.short($0.path))" }, "error", model.error ?? "none")
    exit(0)
}
#endif
