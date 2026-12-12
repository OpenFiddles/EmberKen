# Ember logo

Drawn by **Alyshia** (2026-12-12): a yellow/orange flame with an orange **E**
and a black outline. Solid Ember, no liquid glass.

- `ember-logo-original.jpg` — her original file, untouched.
- `ember-logo.png` — transparent, trimmed (white background removed only;
  her shapes and outline are unchanged).
- `ember-logo-{1024,512,256,128,64,32}.png` — square transparent sizes.
- `generate.py` — regenerates everything from the original (Pillow,
  build-host only). Run it after replacing the original art.

Used in: kernel boot logo (EmberKen `drivers/video/logo/`, `CONFIG_LOGO`),
GRUB menu + Plymouth splash (FlairiumOS), and both project READMEs.
