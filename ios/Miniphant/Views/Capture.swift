import AVFoundation
import PhotosUI
import SwiftUI
import UIKit

// Everything that reaches the camera or the photo library is in this file and
// nowhere else. Where the app is run on somebody's computer to be tested,
// `without-capture/Capture.swift` stands in its place (see typecheck.sh).

/// What the phone has to take pictures with.
enum Capture {
    /// Whether the camera may be used, asking the first time.
    static func cameraAllowed() async -> Bool {
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: true
        case .notDetermined: await AVCaptureDevice.requestAccess(for: .video)
        default: false
        }
    }

    static var hasCamera: Bool {
        AVCaptureDevice.default(for: .video) != nil
    }

    /// Whether the system's own camera screen is there.
    @MainActor static var takesPhotos: Bool {
        UIImagePickerController.isSourceTypeAvailable(.camera)
    }
}

/// The camera, reading QR codes: `onCode` runs on the main actor with the
/// text of each code that comes into view, once per distinct text.
struct QRScanner: UIViewControllerRepresentable {
    let onCode: @MainActor (String) -> Void

    func makeUIViewController(context: Context) -> ScannerController {
        let controller = ScannerController()
        controller.onCode = onCode
        return controller
    }

    func updateUIViewController(_ controller: ScannerController, context: Context) {
        controller.onCode = onCode
    }
}

final class ScannerController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    var onCode: (@MainActor (String) -> Void)?
    private let session = AVCaptureSession()
    private let queue = DispatchQueue(label: "dev.miniphant.scanner")
    private var preview: AVCaptureVideoPreviewLayer?
    private var last: String?

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        guard let camera = AVCaptureDevice.default(for: .video),
            let input = try? AVCaptureDeviceInput(device: camera),
            session.canAddInput(input)
        else { return }
        session.addInput(input)
        let output = AVCaptureMetadataOutput()
        guard session.canAddOutput(output) else { return }
        session.addOutput(output)
        output.setMetadataObjectsDelegate(self, queue: .main)
        output.metadataObjectTypes = [.qr]
        let preview = AVCaptureVideoPreviewLayer(session: session)
        preview.videoGravity = .resizeAspectFill
        view.layer.addSublayer(preview)
        self.preview = preview
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        preview?.frame = view.bounds
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        // Starting blocks; never on the main thread. The session is used
        // from that one serial queue only.
        nonisolated(unsafe) let session = session
        queue.async { session.startRunning() }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        nonisolated(unsafe) let session = session
        queue.async { session.stopRunning() }
    }

    nonisolated func metadataOutput(
        _ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject],
        from connection: AVCaptureConnection
    ) {
        let texts = objects.compactMap { ($0 as? AVMetadataMachineReadableCodeObject)?.stringValue }
        // Delivered on the main queue, as set above.
        MainActor.assumeIsolated {
            for text in texts where text != last {
                last = text
                onCode?(text)
            }
        }
    }
}

/// The system's camera, for one photo; `nil` when it was cancelled.
struct CameraPicker: UIViewControllerRepresentable {
    let done: (UIImage?) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(done: done) }

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let picker = UIImagePickerController()
        picker.sourceType = .camera
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_ picker: UIImagePickerController, context: Context) {}

    final class Coordinator: NSObject, UIImagePickerControllerDelegate,
        UINavigationControllerDelegate
    {
        private let done: (UIImage?) -> Void

        init(done: @escaping (UIImage?) -> Void) { self.done = done }

        func imagePickerController(
            _ picker: UIImagePickerController,
            didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]
        ) {
            done(info[.originalImage] as? UIImage)
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { done(nil) }
    }
}

/// The system's own page to choose pictures on; the app sees only those that
/// were chosen.
private struct PicksPhotos: ViewModifier {
    @Binding var isPresented: Bool
    let picked: ([Data?]) async -> Void
    @ViewState private var picks: [PhotosPickerItem] = []

    func body(content: Content) -> some View {
        content
            .photosPicker(
                isPresented: $isPresented, selection: $picks, maxSelectionCount: 10, matching: .images
            )
            .onChange(of: picks) { _, picks in
                guard !picks.isEmpty else { return }
                self.picks = []
                Task {
                    var pictures: [Data?] = []
                    for pick in picks {
                        pictures.append(try? await pick.loadTransferable(type: Data.self))
                    }
                    await picked(pictures)
                }
            }
    }
}

extension View {
    /// `picked` gets each picture, `nil` for one that could not be read.
    func picksPhotos(isPresented: Binding<Bool>, picked: @escaping ([Data?]) async -> Void) -> some View {
        modifier(PicksPhotos(isPresented: isPresented, picked: picked))
    }
}
