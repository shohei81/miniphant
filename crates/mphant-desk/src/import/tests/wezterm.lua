-- color_scheme = "Not This"
local wezterm = require 'wezterm'
local act = wezterm.action
local config = wezterm.config_builder()
--[[ config.font_size = 40 ]]
config.color_scheme = 'Night (Gogh)'
config.font = wezterm.font("Cascadia Code", { weight = 'Bold' })
config.font_size = 14.0
config.line_height = 1.1
config.window_background_opacity = 0.92
config.macos_window_background_blur = 30
config.scrollback_lines = 3500
config.harfbuzz_features = { 'calt=0', 'ss01' }
config.default_cursor_style = "SteadyBar"
config.send_composed_key_when_left_alt_is_pressed = true
config.colors = {
  tab_bar = { background = '#ffffff' },
  cursor_bg = "rebecca purple",
  ansi = { '#000000', '#aa0000' },
}
config.leader = { key = 'a', mods = 'CTRL' }
config.keys = {
  { key = 'd', mods = 'CMD', action = act.SplitHorizontal { domain = 'CurrentPaneDomain' } },
  { mods = 'CMD|SHIFT', key = 'LeftArrow', action = act.ActivatePaneDirection 'Left' },
  { key = '|', mods = 'LEADER|SHIFT', action = act.SplitVertical { domain = 'CurrentPaneDomain' } },
  { key = 'k', mods = 'CMD', action = act.ClearScrollback 'ScrollbackAndViewport' },
}
os.execute("touch /tmp/it-was-run")
return config
