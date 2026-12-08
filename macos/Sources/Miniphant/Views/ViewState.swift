import SwiftUI

/// `@State` is a macro in the current SDK, and the compiler plugin behind it
/// ships only with Xcode. Naming the property wrapper type through an alias
/// keeps the package buildable with the Command Line Tools alone.
typealias ViewState<Value> = State<Value>
