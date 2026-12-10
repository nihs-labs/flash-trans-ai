// Renders the synthetic OCR fixtures for SPEC-003 / ADR-001.
// Usage (macOS): swift tests/eval/ocr/render_fixtures.swift tests/eval/ocr
// Output: <lang>-<kind>.png + <lang>-<kind>.txt (ground truth, one line per text line).
import AppKit
import Foundation

struct Fixture {
    let name: String
    let lines: [String]
    let font: String
    let size: CGFloat
    let width: Int
    let height: Int
    let style: String // subtitle | game | web | doc
}

let ja = "Hiragino Sans"
let latin = "Helvetica Neue"
let fixtures: [Fixture] = [
    Fixture(name: "ja-subtitle", lines: ["今日はいい天気ですね。", "一緒に散歩に行きませんか？"], font: ja, size: 44, width: 1200, height: 150, style: "subtitle"),
    Fixture(name: "ja-game", lines: ["勇者よ、よくぞ来た。", "この剣を持って魔王を倒すのだ！"], font: ja, size: 36, width: 1000, height: 160, style: "game"),
    Fixture(name: "ja-web", lines: ["東京都は明日から新しい制度を始めると発表しました。", "詳しくは公式サイトをご覧ください。"], font: ja, size: 26, width: 1000, height: 110, style: "web"),
    Fixture(name: "ja-doc", lines: ["第一章 概要", "本書はソフトウェアの使い方を説明します。", "設定画面から言語を選択してください。"], font: ja, size: 28, width: 900, height: 170, style: "doc"),
    Fixture(name: "en-subtitle", lines: ["I never thought we'd make it this far.", "Let's go home before it gets dark."], font: latin, size: 44, width: 1200, height: 150, style: "subtitle"),
    Fixture(name: "en-game", lines: ["You found a Rusty Key!", "Press A to continue."], font: latin, size: 36, width: 1000, height: 160, style: "game"),
    Fixture(name: "en-web", lines: ["The city council announced a new transit plan on Monday.", "Read the full story on our website."], font: latin, size: 26, width: 1000, height: 110, style: "web"),
    Fixture(name: "en-doc", lines: ["Chapter 1: Getting Started", "This guide explains how to install the software.", "Select your language from the settings screen."], font: latin, size: 28, width: 900, height: 170, style: "doc"),
    Fixture(name: "vi-subtitle", lines: ["Tôi chưa bao giờ nghĩ chúng ta đi xa đến vậy.", "Về nhà thôi trước khi trời tối."], font: latin, size: 44, width: 1200, height: 150, style: "subtitle"),
    Fixture(name: "vi-game", lines: ["Bạn nhận được chìa khóa gỉ sét!", "Nhấn A để tiếp tục."], font: latin, size: 36, width: 1000, height: 160, style: "game"),
    Fixture(name: "vi-web", lines: ["Hội đồng thành phố công bố kế hoạch giao thông mới vào thứ Hai.", "Đọc toàn bộ bài viết trên trang của chúng tôi."], font: latin, size: 24, width: 1000, height: 110, style: "web"),
    Fixture(name: "vi-doc", lines: ["Chương 1: Bắt đầu", "Hướng dẫn này giải thích cách cài đặt phần mềm.", "Hãy chọn ngôn ngữ trong màn hình cài đặt."], font: latin, size: 28, width: 900, height: 170, style: "doc"),
]

func render(_ f: Fixture, to dir: URL) throws {
    guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: f.width, pixelsHigh: f.height,
                                     bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                     colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
          let ctx = NSGraphicsContext(bitmapImageRep: rep) else { throw NSError(domain: "render", code: 1) }
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = ctx
    let bounds = NSRect(x: 0, y: 0, width: f.width, height: f.height)

    var color = NSColor.black
    var stroke: NSColor? = nil
    switch f.style {
    case "subtitle":
        // "video frame": dark gradient background, white text with black outline.
        NSGradient(starting: NSColor(calibratedRed: 0.25, green: 0.3, blue: 0.35, alpha: 1),
                   ending: NSColor(calibratedRed: 0.05, green: 0.05, blue: 0.1, alpha: 1))?.draw(in: bounds, angle: 90)
        color = .white; stroke = .black
    case "game":
        NSColor(calibratedRed: 0.08, green: 0.1, blue: 0.35, alpha: 1).setFill(); bounds.fill()
        NSColor.white.setStroke()
        let box = NSBezierPath(roundedRect: bounds.insetBy(dx: 6, dy: 6), xRadius: 10, yRadius: 10)
        box.lineWidth = 4; box.stroke()
        color = .white
    case "web":
        NSColor.white.setFill(); bounds.fill(); color = NSColor(calibratedWhite: 0.13, alpha: 1)
    default:
        NSColor(calibratedRed: 0.98, green: 0.97, blue: 0.93, alpha: 1).setFill(); bounds.fill(); color = .black
    }

    let font = NSFont(name: f.font, size: f.size) ?? NSFont.systemFont(ofSize: f.size)
    let lineH = f.size * 1.35
    let total = lineH * CGFloat(f.lines.count)
    var y = (CGFloat(f.height) + total) / 2 - lineH
    for line in f.lines {
        var attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
        if let s = stroke { attrs[.strokeColor] = s; attrs[.strokeWidth] = -3.0 }
        let str = NSAttributedString(string: line, attributes: attrs)
        let w = str.size().width
        let x = f.style == "subtitle" ? (CGFloat(f.width) - w) / 2 : 24
        str.draw(at: NSPoint(x: x, y: y))
        y -= lineH
    }
    NSGraphicsContext.restoreGraphicsState()
    guard let png = rep.representation(using: .png, properties: [:]) else { throw NSError(domain: "render", code: 2) }
    try png.write(to: dir.appendingPathComponent("\(f.name).png"))
    try (f.lines.joined(separator: "\n") + "\n").write(to: dir.appendingPathComponent("\(f.name).txt"), atomically: true, encoding: .utf8)
}

let out = URL(fileURLWithPath: CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : ".")
for f in fixtures { try render(f, to: out) }
print("rendered \(fixtures.count) fixtures into \(out.path)")
