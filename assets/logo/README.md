# Logos

Approved by **Alyshia** (2026-12-12), built on her hand-drawn flame-E
(`ember-logo-original.jpg`, kept untouched):

- **EmberKen** — her flame, the E now a glowing ember **gem**
  (`emberken-gem-original.webp` source; `emberken-logo.png` transparent
  trimmed, `emberken-logo-{1024,512,256,128,64,32}.png` square sizes).
  `ember-logo*.png` are the same gem art under the earlier filenames.
- **FlairiumOS** — its name in **cursive**, flame dot on the i
  (`flairiumos-wordmark-original.webp` source, spelling verified
  F-l-a-i-r-i-u-m-O-S; `flairiumos-wordmark.png` transparent,
  `-dark.png` on dark ink, `-{1024,640,320}.png` widths).

`generate.py` regenerates everything from the two source files (Pillow,
build-host only). Solid Ember, no liquid glass.

Used in: EmberKen kernel boot logo (`drivers/video/logo/`, `CONFIG_LOGO`),
FlairiumOS GRUB (cursive wordmark + gem menu icons), Plymouth splash
(gem icon + cursive wordmark), and both project READMEs.
