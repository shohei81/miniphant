import SwiftUI
import UIKit

// Stands in the place of `Miniphant/Views/Capture.swift` wherever the app is
// run on a computer: no camera, no photo library, and nothing that asks for
// them. A test that needs a picture brings one.

enum Capture {
    static func cameraAllowed() async -> Bool { false }
    static var hasCamera: Bool { false }
    static var takesPhotos: Bool { false }
}

struct QRScanner: View {
    let onCode: @MainActor (String) -> Void
    var body: some View { Color.clear }
}

struct CameraPicker: View {
    let done: (UIImage?) -> Void
    var body: some View { Color.clear }
}

extension View {
    func picksPhotos(isPresented: Binding<Bool>, picked: @escaping ([Data?]) async -> Void) -> some View {
        self
    }
}
