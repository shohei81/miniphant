# The Mac app, which carries the hub and runs it on this Mac:
#
#   brew trust --tap shohei81/tap
#   brew install --cask shohei81/tap/miniphant-app
#
# packaging/homebrew/fill.sh fills in `version` and `sha256` (the disk
# image's) for each release, and the result is copied into the tap as
# Casks/miniphant-app.rb (docs/releasing.md).
cask "miniphant-app" do
  version "0.1.2"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/shohei81/miniphant/releases/download/v#{version}/Miniphant-#{version}.dmg"
  name "Miniphant"
  desc "Bots and coding sessions on your own machines, from a Mac or a phone"
  homepage "https://shohei81.github.io/miniphant/"

  depends_on arch: :arm64
  depends_on macos: :sonoma

  app "Miniphant.app"

  zap launchctl: "dev.miniphant.app.hub",
      trash:     [
        "~/Library/Application Support/dev.miniphant.app",
        "~/Library/LaunchAgents/dev.miniphant.app.hub.plist",
        "~/Library/Logs/dev.miniphant.app",
        "~/Library/Preferences/dev.miniphant.app.plist",
      ]

  caveats <<~EOS
    Miniphant is not signed by a known developer yet, so macOS refuses to
    open it the first time. Open it once, then choose Open Anyway next to
    Miniphant in System Settings › Privacy & Security, and confirm.

    Your bots and their conversations stay in ~/.mphant when the app is
    removed, even with --zap.
  EOS
end
