// Opens an editor URL in WKWebView, the web view the Mac app uses, and runs a
// script in the page once the document has rendered. Prints what it returns.
// The script can press, move and release the mouse as a person would with
//
//   await webkit.messageHandlers.drag.postMessage([fromX, fromY, toX, toY])
//
//   mac-webview URL script.js
import AppKit
import WebKit

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

guard CommandLine.arguments.count == 3,
      let url = URL(string: CommandLine.arguments[1]),
      let script = try? String(contentsOfFile: CommandLine.arguments[2], encoding: .utf8)
else { fail("Usage: mac-webview URL script.js") }

/// Sends real mouse events to the web view. Events made in the page's own
/// JavaScript wouldn't show which frame WebKit gives them to.
final class Mouse: NSObject, WKScriptMessageHandlerWithReply {
    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage,
                               replyHandler: @escaping (Any?, String?) -> Void) {
        guard let web = message.webView, let window = web.window,
              let points = message.body as? [Double], points.count == 4
        else { return replyHandler(nil, "Send four numbers.") }
        func event(_ type: NSEvent.EventType, _ part: Double) -> NSEvent {
            let x = points[0] + (points[2] - points[0]) * part
            let y = points[1] + (points[3] - points[1]) * part
            return NSEvent.mouseEvent(with: type, location: NSPoint(x: x, y: web.bounds.height - y),
                                      modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                      windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                                      clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!
        }
        let steps = 8
        func move(_ step: Int) {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.03) {
                if step <= steps {
                    web.mouseDragged(with: event(.leftMouseDragged, Double(step) / Double(steps)))
                    move(step + 1)
                } else {
                    web.mouseUp(with: event(.leftMouseUp, 1))
                    replyHandler(true, nil)
                }
            }
        }
        web.mouseDown(with: event(.leftMouseDown, 0))
        move(1)
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let frame = NSRect(x: 0, y: 0, width: 1200, height: 800)
let configuration = WKWebViewConfiguration()
configuration.websiteDataStore = .nonPersistent()
let mouse = Mouse()
configuration.userContentController.addScriptMessageHandler(mouse, contentWorld: .page, name: "drag")
let web = WKWebView(frame: frame, configuration: configuration)
// Off screen, and never in front of the person's own windows.
let window = NSWindow(contentRect: frame.offsetBy(dx: -5000, dy: -5000),
                      styleMask: [.borderless], backing: .buffered, defer: false)
window.contentView = web
window.orderBack(nil)
web.load(URLRequest(url: url))

let ready = "!!document.querySelector('.asciidoc-editor .preview iframe')"
    + "?.contentDocument?.querySelector('[data-editor-rendered] h1')"

func run(attempts: Int) {
    web.evaluateJavaScript(ready) { rendered, _ in
        guard rendered as? Bool == true else {
            if attempts == 0 { fail("The document didn't render in the web view.") }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { run(attempts: attempts - 1) }
            return
        }
        web.callAsyncJavaScript(script, arguments: [:], in: nil, in: .page) { result in
            switch result {
            case .success(let value): print(value as? String ?? "null")
            case .failure(let error): fail("\((error as NSError).userInfo)")
            }
            exit(0)
        }
    }
}
run(attempts: 240)
app.run()
