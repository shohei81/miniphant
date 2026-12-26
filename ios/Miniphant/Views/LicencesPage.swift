import SwiftUI

/// Whose work is in the app, and under what terms.
struct LicencesPage: View {
    private struct Work: Identifiable {
        let name: String
        let terms: String
        let source: String
        var id: String { name }
    }

    private static let works = [
        Work(name: "Miniphant", terms: "Apache-2.0", source: "https://github.com/shohei81/miniphant"),
        Work(name: "Lucide", terms: "ISC", source: "https://github.com/lucide-icons/lucide"),
        Work(name: "Simple Icons", terms: "CC0-1.0", source: "https://github.com/simple-icons/simple-icons"),
        Work(
            name: "alacritty_terminal", terms: "Apache-2.0",
            source: "https://github.com/alacritty/alacritty"),
        Work(
            name: "aws-lc-rs", terms: "Apache-2.0, ISC, OpenSSL",
            source: "https://github.com/aws/aws-lc-rs"),
        Work(
            name: "curve25519-dalek", terms: "BSD-3-Clause",
            source: "https://github.com/dalek-cryptography/curve25519-dalek"),
        Work(
            name: "ed25519-dalek", terms: "BSD-3-Clause",
            source: "https://github.com/dalek-cryptography/curve25519-dalek"),
        Work(
            name: "iroh", terms: "Apache-2.0, MIT, BSD-3-Clause",
            source: "https://github.com/n0-computer/iroh"),
        Work(name: "KaTeX fonts", terms: "OFL-1.1", source: "https://github.com/KaTeX/katex-fonts"),
        Work(name: "Octicons", terms: "MIT", source: "https://github.com/primer/octicons"),
        Work(name: "RaTeX", terms: "MIT", source: "https://github.com/erweixin/RaTeX"),
        Work(name: "resvg", terms: "Apache-2.0, MIT", source: "https://github.com/linebender/resvg"),
        Work(name: "russh", terms: "Apache-2.0", source: "https://github.com/warp-tech/russh"),
        Work(name: "rustls", terms: "Apache-2.0, ISC, MIT", source: "https://github.com/rustls/rustls"),
        Work(name: "Tokio", terms: "MIT", source: "https://github.com/tokio-rs/tokio"),
        Work(name: "UniFFI", terms: "MPL-2.0", source: "https://github.com/mozilla/uniffi-rs"),
    ]

    @Environment(\.openURL) private var openURL

    var body: some View {
        CardPage {
            CardGroup {
                ForEach(Self.works) { work in
                    Button {
                        if let url = URL(string: work.source) { openURL(url) }
                    } label: {
                        CardRow(title: work.name, detail: work.terms) {
                            Icon(.externalLink, size: 18).foregroundStyle(Theme.tertiary)
                        }
                    }
                }
            }
            .buttonStyle(.cardRow)
            ForEach(Self.notices, id: \.of) { notice in
                CardSection(title: notice.of) {
                    Text(verbatim: notice.text).type(.caption).foregroundStyle(Theme.secondary)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(Space.x16)
                        .panel(Theme.card)
                }
            }
        }
        .page(String(localized: "Licences"))
    }

    /// The notices whose terms ask for them to come along.
    private static let notices = [
        (of: "Lucide", text: lucide), (of: "Octicons", text: octicons),
        (of: "curve25519-dalek, ed25519-dalek, iroh", text: bsd),
    ]

    private static let lucide = """
        Copyright (c) 2026 Lucide Icons and Contributors

        Permission to use, copy, modify, and/or distribute this software for any purpose with or \
        without fee is hereby granted, provided that the above copyright notice and this permission \
        notice appear in all copies.

        THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS \
        SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL \
        THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY \
        DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF \
        CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE \
        OR PERFORMANCE OF THIS SOFTWARE.

        The MIT License (MIT) (for the icons that come from Feather)

        Copyright (c) 2013-present Cole Bemis

        Permission is hereby granted, free of charge, to any person obtaining a copy of this \
        software and associated documentation files (the "Software"), to deal in the Software \
        without restriction, including without limitation the rights to use, copy, modify, merge, \
        publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons \
        to whom the Software is furnished to do so, subject to the following conditions:

        The above copyright notice and this permission notice shall be included in all copies or \
        substantial portions of the Software.

        THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, \
        INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR \
        PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE \
        FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR \
        OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER \
        DEALINGS IN THE SOFTWARE.
        """

    private static let octicons = """
        MIT License

        Copyright (c) 2026 GitHub Inc.

        Permission is hereby granted, free of charge, to any person obtaining a copy of this \
        software and associated documentation files (the "Software"), to deal in the Software \
        without restriction, including without limitation the rights to use, copy, modify, merge, \
        publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons \
        to whom the Software is furnished to do so, subject to the following conditions:

        The above copyright notice and this permission notice shall be included in all copies or \
        substantial portions of the Software.

        THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, \
        INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR \
        PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE \
        FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR \
        OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER \
        DEALINGS IN THE SOFTWARE.
        """

    private static let bsd = """
        Copyright (c) 2016-2021 isis agora lovecruft. All rights reserved.

        Copyright (c) 2016-2021 Henry de Valence. All rights reserved.

        Copyright (c) 2025-2026 The Beneficial AI Foundation. All rights reserved.

        Copyright (c) 2017-2019 isis agora lovecruft. All rights reserved.

        Copyright (c) 2020 Tailscale Inc & AUTHORS.

        Redistribution and use in source and binary forms, with or without modification, are \
        permitted provided that the following conditions are met:

        1. Redistributions of source code must retain the above copyright notice, this list of \
        conditions and the following disclaimer.

        2. Redistributions in binary form must reproduce the above copyright notice, this list of \
        conditions and the following disclaimer in the documentation and/or other materials provided \
        with the distribution.

        3. Neither the name of the copyright holder nor the names of its contributors may be used to \
        endorse or promote products derived from this software without specific prior written \
        permission.

        THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS \
        OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF \
        MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE \
        COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, \
        EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF \
        SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) \
        HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR \
        TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, \
        EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
        """
}
