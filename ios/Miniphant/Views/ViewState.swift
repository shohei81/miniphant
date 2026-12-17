import SwiftUI

/// `@State` is a macro in the current SDK, and the compiler plugin behind it
/// ships only with Xcode. Naming the property wrapper type through an alias
/// keeps `typecheck.sh` working with the Command Line Tools alone, as the
/// Mac app does (macos/Sources/Miniphant/Views/ViewState.swift).
typealias ViewState<Value> = State<Value>
