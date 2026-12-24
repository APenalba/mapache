import Foundation

enum Signature {
    /// With a free Apple account it lasts seven days, and then iOS does not open the app any more.
    /// The profile is signed, but the property list inside is plain text.
    static let ends: Date? = {
        guard let url = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
            let profile = try? Data(contentsOf: url),
            let start = profile.range(of: Data("<?xml".utf8))?.lowerBound,
            let end = profile.range(of: Data("</plist>".utf8), in: start..<profile.endIndex),
            let plist = try? PropertyListSerialization.propertyList(
                from: profile[start..<end.upperBound], format: nil)
        else { return nil }
        return (plist as? [String: Any])?["ExpirationDate"] as? Date
    }()
}
