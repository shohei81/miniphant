import Foundation

/// Files of sessions that the user keeps on this Mac.
enum Downloads {
    /// Writes a file into the user's downloads, under a name nothing has there
    /// yet. macOS treats it like one of the web: an agent may have written it.
    static func keep(_ data: Data, as name: String) throws -> URL {
        let folder = try FileManager.default.url(
            for: .downloadsDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        return try keep(data, as: name, in: folder)
    }

    static func keep(_ data: Data, as name: String, in folder: URL) throws -> URL {
        let ending = (name as NSString).pathExtension
        let stem = (name as NSString).deletingPathExtension
        var file = folder.appending(path: name)
        var count = 1
        while true {
            do {
                try data.write(to: file, options: .withoutOverwriting)
                break
            } catch CocoaError.fileWriteFileExists {
                count += 1
                let next = "\(stem) \(count)"
                file = folder.appending(path: ending.isEmpty ? next : "\(next).\(ending)")
            }
        }
        var values = URLResourceValues()
        values.quarantineProperties = [
            kLSQuarantineTypeKey as String: kLSQuarantineTypeOtherDownload
        ]
        try file.setResourceValues(values)
        return file
    }
}
