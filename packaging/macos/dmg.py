# dmgbuild settings for the macOS disk image: AnyGenesis.app on the left and the Applications
# folder on the right of the arrow assets.swift draws. `cargo xtask release` passes the built
# app and the background with -D app=<path> -D background=<path>.
import os.path

# dmgbuild runs this file with `defines` already set.
application = defines["app"]  # noqa: F821
appname = os.path.basename(application)

format = "ULFO"
filesystem = "HFS+"
files = [application]
symlinks = {"Applications": "/Applications"}
# No hide_extensions: it writes Finder info onto the bundle, which every copy keeps and which
# codesign --strict refuses.

background = defines["background"]  # noqa: F821
# The background's 660 x 400 and the title bar.
window_rect = ((200, 240), (660, 422))
default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
show_icon_preview = False
include_icon_view_settings = True
include_list_view_settings = False

arrange_by = None
icon_size = 128
text_size = 13
icon_locations = {
    appname: (180, 200),
    "Applications": (480, 200),
}
