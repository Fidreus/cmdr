cask "cmdr" do
  arch arm: "aarch64", intel: "x86_64"

  version "0.63.0"
  sha256 arm:   "94b96beacbc4ad01cb00e508ccab27b50bbff23efe8d6e28f3f428d057ce7b55",
         intel: "79e3690628cdb2b6663be749dd8a591edf4541ade7b35623f0fbe5eaac7ac5e0"

  url "https://license.getcmdr.com/download/#{version}/#{arch}"
  name "Cmdr"
  desc "Keyboard-driven dual-pane file manager"
  homepage "https://getcmdr.com/"

  livecheck do
    url "https://getcmdr.com/latest.json"
    strategy :json do |json|
      json["version"]
    end
  end

  auto_updates true
  depends_on :macos

  app "Cmdr.app"
  # The `cmdr <path>` terminal command, a script inside the bundle. Homebrew links it into its
  # own bin, and Cmdr's app menu then reads it as Homebrew's and leaves it alone.
  binary "#{appdir}/Cmdr.app/Contents/Resources/bin/cmdr"

  # Hand "Show in Finder" back before leaving. macOS routes it by bundle id, through the
  # undocumented NSFileViewer key of the global preferences domain, and when that id names an
  # app that is gone it does NOT fall back to Finder: the command silently does nothing, in
  # every app, machine-wide, until someone clears the key by hand. Cmdr only ever writes it
  # when the user asks (Settings > Behavior > Navigation & file ops), so uninstalling has to
  # take it back out.
  #
  # In uninstall, never only in zap: zap runs on `brew uninstall --zap` alone, and a plain
  # `brew uninstall cmdr` is the case that would break someone's Mac. The test on the current
  # value is the other half: Path Finder and ForkLift write the same key, and clearing it
  # blind would unregister theirs. Only this one key is touched, never the plist holding it.
  #
  # Known cost: Homebrew runs uninstall directives for `brew reinstall` and for a `--greedy`
  # upgrade too, and nothing in the cask DSL distinguishes those from a real uninstall. Both
  # leave the switch off, which the user can turn back on in Settings. A dangling key can't be
  # turned back on by anyone.
  uninstall script: {
    executable:   "/bin/sh",
    args:         [
      "-c",
      'if [ "$(/usr/bin/defaults read -g NSFileViewer 2>/dev/null)" = "com.veszelovszki.cmdr" ]; then ' \
      "/usr/bin/defaults delete -g NSFileViewer; fi",
    ],
    must_succeed: false,
  }

  zap trash: [
    "~/Library/Application Scripts/com.veszelovszki.cmdr.finder-extension",
    "~/Library/Application Support/com.veszelovszki.cmdr",
    "~/Library/Caches/com.veszelovszki.cmdr",
    "~/Library/Containers/com.veszelovszki.cmdr.finder-extension",
    "~/Library/Logs/com.veszelovszki.cmdr",
    "~/Library/Preferences/com.veszelovszki.cmdr.plist",
    "~/Library/WebKit/com.veszelovszki.cmdr",
  ]
end
