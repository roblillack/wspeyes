# wspeyes

South Park eyes that follow the pointer, for Wayland: a port of Audin
Malmin's [speyes](https://www.okb-1.org/speyes/speyes.html) Window Maker
dockapp, using its original pixmaps, as an
[iconlet](https://github.com/roblillack/iconlets). It has no window to
show. Kenny, Kyle, Stan or Cartman lives in the icon of a window that the
compositor keeps minimized.

![wspeyes in canoe](screenshot.png)

Like speyes, the dude's eyes follow the pointer. If the pointer doesn't move
for a minute, he dozes off and his eyes close slowly, and he wakes up when
it moves again. Activating the icon (double-clicking it, in canoe) switches
to the next dude, as a middle or right click does in speyes, and the title,
shown under the icon, gives his name.

With xx-iconlet-v1, the dude says what he's known for in the
icon's tooltip, the icon's menu (a right click, in canoe) picks any of the
dudes, and he opens his mouth while the icon is selected.

Wayland tells clients where the pointer is only over their own surfaces,
and never where their windows or icons are, so wspeyes needs three things
from the compositor:

* the draft
  [xx-iconlet-v1](https://github.com/roblillack/iconlets#the-xx-iconlet-v1-protocol)
  protocol, to declare its window an iconlet, which the compositor keeps
  minimized and out of window lists and switchers, learn where its icon is,
  and draw the icon itself;
* cursor sessions of
  [`ext-image-copy-capture-v1`](https://wayland.app/protocols/ext-image-copy-capture-v1),
  one per output, which report where the pointer is;
* [`xdg-toplevel-icon-v1`](https://wayland.app/protocols/xdg-toplevel-icon-v1)
  for an icon of the dude looking ahead until the first drawing.

[Canoe](https://github.com/roblillack/canoe) has all of them. Without cursor
sessions, the dude looks straight ahead. Without xx-iconlet-v1, wspeyes asks
to be minimized after its window is mapped and whenever it gets activated,
and its icon shows the dude looking ahead.

## Installation

You need a Wayland compositor with the protocols above, ideally
[Canoe](https://github.com/roblillack/canoe), a stacking Wayland compositor
with Windows 3.x looks, where wspeyes is at home among the other icons on the
desktop. Canoe's README explains how to install it.

wspeyes itself is a single binary. With a
[Rust toolchain](https://www.rust-lang.org/tools/install) (1.88 or newer),
install it from [crates.io](https://crates.io/crates/wspeyes):

    cargo install wspeyes

or the latest version from GitHub:

    cargo install --git https://github.com/roblillack/wspeyes

Both put `wspeyes` into `~/.cargo/bin`. For the man page, run this in a
checkout of the repository:

    install -Dm644 wspeyes.1 ~/.local/share/man/man1/wspeyes.1

Then start it from within your Wayland session, for example from the script
that starts your desktop:

    wspeyes &

## Usage

    wspeyes [-d display] [-f face] [-p color] [-t msec]

* `-d display`: connect to the Wayland display socket `display`, a name in
  `$XDG_RUNTIME_DIR` or an absolute path
* `-f face`: `kenny`, `kyle`, `stan` or `cartman` (random by default)
* `-p color`: color of the pupils, as an X11 color name, `#RRGGBB` or
  `rgb:RR/GG/BB` (default black)
* `-t msec`: milliseconds between doze mode steps (default 125). The dude
  dozes off after 480 of them, and his eyes take seven to close or open.

Compared to speyes, the long options are gone, and `-w` and `-s` have no
Wayland equivalent. The pupils follow the pointer as soon as it moves rather
than every `-t` milliseconds. speyes moved the right pupil up or down as if
the pointer were five pixels higher than it was. wspeyes doesn't.

## Building

    git clone https://github.com/roblillack/wspeyes
    cd wspeyes
    cargo build --release

The binary ends up in `target/release/wspeyes`. wspeyes is built on the
[iconlets](https://github.com/roblillack/iconlets) library, which has more
tiny Wayland programs like this one.

## License

GPL-2.0-or-later, like speyes. See [COPYING](COPYING).
