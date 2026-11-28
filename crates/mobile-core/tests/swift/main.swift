// Swift smoke test of the generated bindings against the host library
// (scripts/mobile-bindings.sh --swift-smoke). A Swift `LocalModel` backs the
// core, exercising the foreign-trait callback path the phone apps will use.
import Foundation

/// Emits blank-only posteriors: every phone comes out as an error, which is
/// enough to drive the whole pipeline through the FFI.
final class BlankModel: LocalModel, @unchecked Sendable {
    let labels: [String]
    init(labels: [String]) { self.labels = labels }
    func version() -> String { "swift-blank" }
    func vocab() -> ModelVocab { ModelVocab(blankId: 0, labels: labels) }
    func logPosteriors(samples: [Float]) throws -> Posteriors {
        let frames = samples.count / 320
        let v = labels.count
        let lo = Float(log(0.001 / Double(v - 1)))
        var data = [Float](repeating: lo, count: frames * v)
        for t in 0..<frames { data[t * v] = Float(log(0.999)) }
        return Posteriors(frames: UInt32(frames), vocab: UInt32(v), data: data)
    }
}

func fail(_ msg: String) -> Never { FileHandle.standardError.write((msg + "\n").data(using: .utf8)!); exit(1) }

let args = CommandLine.arguments
guard args.count == 3 else { fail("usage: smoke <content_dir> <vocab_labels_file>") }
let labels = try String(contentsOfFile: args[2], encoding: .utf8).split(separator: "\n").map(String.init)
let config = MobileCoreConfig(
    contentDir: args[1], modelPath: nil, modelVocabPath: nil, modelVersion: nil,
    mddModelPath: nil, lexiconPath: nil, l1: "zh", accent: "us", threads: 1)

// `new` without a model path is a typed Swift error.
do { _ = try MobileCore(config: config); fail("expected CoreError.Config") }
catch CoreError.Config(let reason) { print("new without model: Config(\(reason))") }

let core = try MobileCore.withModel(config: config, model: BlankModel(labels: labels))
let itemId = "6f1d3f0e-0000-4000-8000-000000000001"
let manifest = """
{"pack_id":"swift","version":1,"items":[{"id":"\(itemId)","content_id":"w-think","type":"word",
"text":"think","phones":"TH IH1 NG K","skills":["phone:TH"],"primary_skill":"phone:TH",
"level":"A1","l1_tags":["zh"]}],"audio":[]}
"""
let info = try core.loadPack(manifestJson: manifest, dir: NSTemporaryDirectory())
guard info.items == 1 else { fail("items \(info.items)") }

// 0.3 s quiet, 1 s tone, 0.3 s quiet as PCM16 LE.
var pcm = Data()
for i in 0..<Int(1.6 * 16000) {
    let t = Double(i) / 16000
    let s = (t >= 0.3 && t < 1.3) ? 0.3 * sin(2 * Double.pi * 220 * t) : 0.0005 * sin(Double(i))
    withUnsafeBytes(of: Int16(s * 32767).littleEndian) { pcm.append(contentsOf: $0) }
}
let r = try core.scoreOffline(itemId: itemId, pcm1616k: pcm)
guard r.firstPass, r.phones.count == 4, r.modelVersion.hasPrefix("swift-blank+") else { fail("bad result \(r)") }
print("scored: overall \(r.overall0100), phones \(r.phones.map { "\($0.expected):\($0.verdict)" })")

do { _ = try core.scoreOffline(itemId: itemId, pcm1616k: Data(count: 3)); fail("expected Audio") }
catch CoreError.Audio(let code, _) { print("odd bytes: Audio(\(code))") }

let tips = try core.feedback(localResult: r, l1: nil, uiLang: "en")
print("feedback: \(tips.count) tips, first: \(tips.first?.message ?? "-")")
let entry = try core.batchEntryJson(result: r)
guard entry.contains("\"local_result\"") else { fail("entry \(entry)") }
let next = try core.nextOfflineItem(state: OfflineState(
    learnerStateJson: nil, sessionJson: nil, uiLang: "en",
    nowUnixMs: Int64(Date().timeIntervalSince1970 * 1000)))
print("next item: \(next?.text ?? "none") (\(next?.reason ?? "-"))")
print("swift smoke ok")
