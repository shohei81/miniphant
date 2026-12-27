# App icon

`source.png` is the icon: a white elephant on black. The platform files are made from it:

- `macos/Resources/Miniphant.icns`: the source with rounded corners cut out, at 824 of 1024 pixels as macOS icons are, with no border or edge stroke.
- `android/app/src/main/res/mipmap-xxxhdpi/ic_launcher_foreground.png`: the elephant alone on transparency, for the adaptive icon and its monochrome layer; the background is black.
- `ios/Miniphant/Assets.xcassets/AppIcon.appiconset`: the source at 1024 pixels, whose corners iOS rounds; for dark icons the elephant alone on transparency, which iOS puts on its own dark ground; for tinted ones the source in greys alone.
- `linux/data/dev.miniphant.Miniphant.png`: the source with rounded corners at 512 pixels, the Linux app's icon.
- `rounded.png`: the source with rounded corners at 256 pixels, shown in the repository README.
