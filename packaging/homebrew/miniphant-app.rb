# The Mac app, which carries the hub and runs it on this Mac:
#
#   brew trust --tap shohei81/tap
#   brew install --cask shohei81/tap/miniphant-app
#
# packaging/homebrew/fill.sh fills in `version` and `sha256` (the disk
# image's) for each release, and the result is copied into the tap as
# Casks/miniphant-app.rb (docs/releasing.md).
cask "miniphant-app" do
  version "0.1.22"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/shohei81/miniphant/releases/download/v#{version}/Miniphant-#{version}.dmg"
  name "Miniphant"
  desc "Keyboard-first environment for coding agents on your own machines"
  homepage "https://shohei81.github.io/miniphant/"

  depends_on arch: :arm64
  depends_on macos: :sonoma

  app "Miniphant.app"

  # Up to 0.1.18 the app was dev.miniphant.app.
  zap launchctl: ["dev.miniphant.Miniphant.hub", "dev.miniphant.app.hub"],
      trash:     [
        "~/Library/Application Support/dev.miniphant.app",
        "~/Library/Application Support/dev.miniphant.Miniphant",
        "~/Library/Caches/dev.miniphant.Miniphant",
        "~/Library/HTTPStorages/dev.miniphant.Miniphant",
        "~/Library/LaunchAgents/dev.miniphant.app.hub.plist",
        "~/Library/LaunchAgents/dev.miniphant.Miniphant.hub.plist",
        "~/Library/Logs/dev.miniphant.app",
        "~/Library/Logs/dev.miniphant.Miniphant",
        "~/Library/Preferences/dev.miniphant.app.plist",
        "~/Library/Preferences/dev.miniphant.Miniphant.plist",
      ]

  caveats <<~EOS
    Miniphant is not signed by a known developer yet, so macOS refuses to
    open it the first time. Open it once, then choose Open Anyway next to
    Miniphant in System Settings › Privacy & Security, and confirm.

    Sessions go on in the background when the app is removed. End them
    first, by turning off Run agents on this Mac in the app's Settings ›
    Devices or, in a terminal:
      ~/Library/Application\\ Support/dev.miniphant.Miniphant/bin/mphd terminals stop
    What the hub keeps, in ~/.mphant, stays, even with --zap.
  EOS
end
