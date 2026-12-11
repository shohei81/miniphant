# The disk image's window, as dmgbuild settings. DS_Store and background.tiff
# beside this file are what dmgbuild wrote for it; release.sh copies them into
# the image, so a release needs no dmgbuild. After changing this file, make
# them again from this directory and copy them out of the image:
#
#   mkdir -p app/Miniphant.app && uvx dmgbuild -s layout.py Miniphant layout.dmg
#   hdiutil attach -nobrowse -readonly -mountpoint mnt layout.dmg
#   cp mnt/.DS_Store DS_Store && cp mnt/.background.tiff background.tiff
#
# The background names the volume, so it shows only on a volume named
# Miniphant, as release.sh makes it.
format = "UDRO"
files = ["app/Miniphant.app"]
symlinks = {"Applications": "/Applications"}
icon_size = 128
text_size = 13
window_rect = ((200, 200), (540, 360))
default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
arrange_by = None
icon_locations = {"Miniphant.app": (140, 165), "Applications": (400, 165)}
background = "builtin-arrow"
