import Foundation

/// The widths of the window's regions, as `docs/visual-design.md` sets them.
public enum Layout {
    public static let columnMin: Double = 700
    public static let columnMax: Double = 880
    /// The share of the centre the reading column takes between its bounds.
    public static let columnShare: Double = 0.64
    /// Space kept free beside the column, both sides together.
    public static let columnMargin: Double = 48

    public static let sidebarDefault: Double = 280
    public static let sidebarMin: Double = 264
    public static let sidebarMax: Double = 420

    /// The reading column in a centre `centre` wide: 64 % of it between 700
    /// and 880, never wider than the centre minus 48.
    public static func column(centre: Double) -> Double {
        max(0, min(min(max(columnMin, centre * columnShare), columnMax), centre - columnMargin))
    }

    /// A sidebar width the user dragged to, kept within its bounds.
    public static func sidebar(_ width: Double) -> Double {
        min(max(width, sidebarMin), sidebarMax)
    }
}

/// How long ago something last happened, in a row's trailing slot.
public enum Age {
    /// `now` in its language, `4m`, `3h`, `2d`, `3w`; seconds are elapsed time.
    public static func text(seconds: Double, now: String) -> String {
        let minutes = Int(max(0, seconds) / 60)
        if minutes < 1 { return now }
        if minutes < 60 { return "\(minutes)m" }
        let hours = minutes / 60
        if hours < 24 { return "\(hours)h" }
        let days = hours / 24
        if days < 7 { return "\(days)d" }
        return "\(days / 7)w"
    }
}
