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
  desc "Hub and command-line client for coding agents on your own machines"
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
      The hub keeps its devices and identity in ~/.mphant. Once it runs, show a
      code that connects a phone or another computer with:
        mphd pair

      Sessions go on while the hub is restarted or upgraded. Before
      uninstalling, end them with:
        mphd terminals stop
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
    ENV["MPHANT_LISTEN"] = free_port.to_s
    hub = spawn bin/"mphd"
    begin
      sleep 1 until File.exist?(testpath/"hub/listen")
      assert_match "\"login\":", shell_output("#{bin}/mphd join --name test")
      assert_match(/\Atest\tcontrol\t/, shell_output("#{bin}/mphd devices"))
    ensure
      Process.kill "TERM", hub
      Process.wait hub
      system bin/"mphd", "terminals", "stop", "--yes"
    end
    assert_match "not logged in", shell_output("#{bin}/mph sessions 2>&1", 1)
  end
end
