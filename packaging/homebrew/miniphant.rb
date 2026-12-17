# The hub (mphd) and the command line (mph), for a machine without the Mac
# app: a server, a second Mac. Built from the tagged source.
#
#   brew trust --tap shohei81/tap
#   brew install shohei81/tap/miniphant
#   brew services start miniphant
#
# The source is the release's own miniphant-<version>.tar.gz (`git archive`
# of the tagged commit), so its checksum is known before the tag is pushed.
# packaging/homebrew/fill.sh fills in `url` and `sha256` and the result is
# attached to the release, to be copied into the tap (docs/releasing.md).
class Miniphant < Formula
  desc "Hub and command-line client for Miniphant bots and coding sessions"
  homepage "https://github.com/shohei81/miniphant"
  url "https://github.com/shohei81/miniphant/releases/download/v0.0.1/miniphant-0.0.1.tar.gz"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"
  license "Apache-2.0"
  head "https://github.com/shohei81/miniphant.git", branch: "main"

  depends_on "rust" => :build

  def install
    system "cargo", "install", *std_cargo_args(path: "crates/mphantd")
    system "cargo", "install", *std_cargo_args(path: "crates/mphant")
  end

  def caveats
    <<~EOS
      The hub keeps its bots, devices and identity in ~/.mphant and listens
      on 127.0.0.1:4747. For a phone or another machine to reach it, have it
      listen on an address they can reach (a Tailscale address is the simple
      way): set MPHANT_LISTEN in the service, or run it by hand:
        MPHANT_LISTEN=100.64.0.7:4747 mphd
      Then pair a device with the address in its link:
        mphd pair phone --addr 100.64.0.7:4747
    EOS
  end

  service do
    run [opt_bin/"mphd"]
    keep_alive successful_exit: false
    log_path var/"log/mphd.log"
    error_log_path var/"log/mphd.log"
  end

  test do
    ENV["MPHANT_HOME"] = (testpath/"hub").to_s
    ENV["MPHANT_VAULT"] = "file"
    link = shell_output("#{bin}/mphd pair test --addr 127.0.0.1:4747 2>/dev/null")
    assert_match %r{\Amphant://127\.0\.0\.1:4747/}, link
    assert_equal "test\tcontrol\n", shell_output("#{bin}/mphd devices")
    assert_match "not logged in", shell_output("#{bin}/mph sessions 2>&1", 1)
  end
end
