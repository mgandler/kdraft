#!/usr/bin/env python3
"""Records the animations in the README with the editor's headless mode.

    scripts/fetch-fixtures.sh                    # the demo board (once)
    cargo build --release -p kdraft-ui
    python3 scripts/readme-gifs/record.py        # all scenes -> docs/img/*.gif

Needs Python 3 with Pillow, and ffmpeg on PATH. Each scene is a script for
`kdraft-gui --screenshot --script` (see docs/GUI.md, Headless screenshots):
the editor runs without a window, every `shot` step is one frame. The
pointer is not part of those frames; it is drawn afterwards from the
positions the script used, together with the caption bar.

Scenes whose names start with `kicad-` need kicad-cli (plots, 3D renders)
and are not recorded by default; name them to record them. With kicad-cli
installed the other scenes show KiCad's plots instead of the preview.

Without Python on the machine that has KiCad: `--emit DIR` writes the
scripts into DIR/<scene>/, capture.cmd (Windows) runs kdraft-gui on each
of them, and `--assemble DIR` turns the captured frames into GIFs later,
here or elsewhere. The KiCad project is expected in DIR/demo/.

The board is KiCad's demo "RoyalBlue54L Feather" (Lord's Boards,
CERN-OHL-P v2), fetched by scripts/fetch-fixtures.sh. The STEP model of
the scene `step-views` is kdraft's own (fixtures/step/
controller-module.step, made by the test `write_demo_model`); that scene
needs a build with the `step` feature (the default) and, the first time,
about a minute for the kernel.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
W, H = 1200, 760  # logical size of the editor
FPS = 20  # frames per second while something moves
BAR = 38  # caption bar under the frame, px
BOARD = "RoyalBlue54L-Feather"
START = f"../demo/{BOARD}.kicad_pcb"  # seen from a scene's folder
MODEL = "controller-module.step"
DEMO = ROOT / "fixtures-ext" / "10"

CURSOR = [(0, 0), (0, 17), (4, 13), (7, 20), (10, 19), (7, 12), (12, 12)]


class Rec:
    """Collects script steps and, per shot, what to draw on the frame."""

    def __init__(self, name, start):
        self.name = name
        self.start = start  # file the editor opens
        self.steps = []
        self.frames = []
        self.pointer = (W * 0.55, H * 0.55)
        self.caption = ""
        self.show_pointer = True
        # GIF colours: by default 160, chosen from what changes between
        # frames; True takes 256 from all frames (scenes with shaded
        # pictures, whose colours cover few pixels for a short time).
        self.full_palette = False

    def raw(self, **step):
        self.steps.append(step)

    def shot(self, sec, click=False):
        n = len(self.frames)
        self.raw(shot=f"f{n:04d}.png")
        self.frames.append(
            {
                "file": f"f{n:04d}.png",
                "sec": sec,
                "pointer": list(self.pointer) if self.show_pointer else None,
                "click": click,
                "caption": self.caption,
            }
        )

    def park(self, x, y):
        """Puts the pointer somewhere without recording the way there."""
        self.pointer = (x, y)
        self.raw(move=[x, y])

    def say(self, text):
        self.caption = text

    def hold(self, sec):
        self.shot(sec)

    def settle(self):
        self.raw(settle=True)

    def wait(self, ms):
        self.raw(wait=ms)

    def _path(self, x, y, sec):
        x0, y0 = self.pointer
        n = max(2, round(sec * FPS))
        for k in range(1, n + 1):
            t = k / n
            e = t * t * (3 - 2 * t)  # ease in and out
            yield x0 + (x - x0) * e, y0 + (y - y0) * e

    def move(self, x, y, sec=0.5):
        for p in self._path(x, y, sec):
            self.pointer = p
            self.raw(move=[round(p[0], 1), round(p[1], 1)])
            self.shot(1 / FPS)

    def click(self, x, y, sec=0.5, settle=True):
        self.move(x, y, sec)
        self.raw(click=[x, y])
        if settle:
            self.settle()
        self.shot(0.15, click=True)

    def drag(self, x0, y0, x1, y1, sec=1.0, approach=0.5):
        self.move(x0, y0, approach)
        self.raw(press=[x0, y0])
        self.shot(0.15, click=True)
        for p in self._path(x1, y1, sec):
            self.pointer = p
            self.raw(move=[round(p[0], 1), round(p[1], 1)])
            self.shot(1 / FPS)
        self.raw(release=[x1, y1])
        self.settle()
        self.shot(0.15)

    def scroll(self, dy, sec=0.6, steps=6):
        """Wheel at the pointer; the panel under it scrolls."""
        for _ in range(steps):
            self.raw(scroll=[0, dy / steps])
            self.shot(sec / steps)

    def key(self, name, mods=""):
        step = {"key": name}
        if mods:
            step["mods"] = mods
        self.steps.append(step)

    def type(self, text, per=0.08):
        for ch in text:
            self.raw(text=ch)
            self.shot(per)

    def cmd(self, command, /, **args):
        self.raw(cmd=command, args=args)

    def ui(self, name):
        self.raw(ui=name)


# --- scenes -----------------------------------------------------------------
#
# Positions are logical pixels in a 1200 x 760 editor with default settings
# and the demo board. PAGE_Y are the page thumbnails, top to bottom.

PAGE_X, PAGE_Y = 46, [107, 180, 253]


def scene_set():
    r = Rec("drawing-set", START)
    r.wait(2500)
    r.settle()
    r.ui("clear_toasts")
    r.park(640, 630)
    r.say("kdraft-gui RoyalBlue54L-Feather.kicad_pcb: a drawing set from the board file")
    r.hold(2.2)
    r.say("Assembly top: reference designators are placed without overlaps")
    r.click(PAGE_X + 90, PAGE_Y[1])
    r.hold(1.0)
    r.click(590, 330)
    r.ui("fit_selection")
    r.settle()
    r.hold(2.4)
    r.key("Escape")
    r.ui("fit_page")
    r.settle()
    r.say("Assembly bottom, seen from the bottom")
    r.click(PAGE_X + 90, PAGE_Y[2])
    r.hold(1.6)
    r.say("Drill drawing with one symbol per tool, drill table, layer stack")
    r.key("PageDown")
    r.settle()
    r.hold(2.4)
    r.say("Bill of materials (from the schematic when kicad-cli is installed)")
    r.key("PageDown")
    r.settle()
    r.hold(2.4)
    r.say("Fabrication drawing with board dimensions and notes")
    r.click(PAGE_X + 90, PAGE_Y[0])
    r.hold(2.0)
    return r


def _open(r, pages_down=0):
    """Common start: document open, toasts gone, `pages_down` pages on."""
    r.wait(2500)
    r.settle()
    r.ui("clear_toasts")
    for _ in range(pages_down):
        r.key("PageDown")
    r.settle()


def _zoom_to_view(r):
    r.raw(click=[590, 330])
    r.ui("fit_selection")
    r.settle()
    r.wait(600)
    r.settle()
    r.park(700, 610)


def scene_annotate():
    r = Rec("annotate", START)
    _open(r, 1)
    _zoom_to_view(r)
    # The view's name: moved where it suits, switched off, put back.
    r.say("A view's name sits under it; drag it where it suits")
    r.drag(590, 513, 452, 545, sec=1.0, approach=0.6)
    r.hold(1.0)
    r.say("...or switch it off")
    r.click(1004, 325, sec=0.8)
    r.settle()
    r.hold(1.4)
    r.click(1004, 325, sec=0.4)
    r.click(1101, 327, sec=0.4)
    r.settle()
    r.key("Escape")
    r.park(700, 610)
    r.say("Callouts (B): pick a part, place the balloon. The numbers count up.")
    r.hold(1.2)
    r.key("B")
    for part, balloon in [((486, 425), (455, 565)), ((584, 390), (590, 565)), ((660, 447), (725, 565))]:
        r.click(*part, sec=0.6, settle=False)
        r.hold(0.25)
        r.click(*balloon, sec=0.5, settle=False)
        r.hold(0.5)
    r.key("Escape")
    r.key("Escape")
    r.say("Dimensions (D) snap to pads, holes and outline points")
    r.key("D")
    r.click(343, 313, sec=0.7, settle=False)
    r.hold(0.3)
    r.click(840, 313, sec=0.9, settle=False)
    r.hold(0.3)
    r.click(600, 258, sec=0.6, settle=False)
    r.hold(1.2)
    r.key("Escape")
    r.key("V")
    r.say("They are attached to the board: move the view and everything follows")
    r.drag(770, 480, 700, 440, sec=1.3, approach=0.7)
    r.hold(0.4)
    r.drag(700, 440, 790, 500, sec=1.3, approach=0.1)
    r.hold(2.2)
    return r


ALIGN_TOP, DISTRIBUTE_H = (1007, 95), (1093, 95)


def scene_arrange():
    r = Rec("arrange", START)
    _open(r, 3)
    # Before the first frame: a smaller drill drawing, and the three items
    # scattered so that there is something to arrange.
    r.raw(click=[500, 375])
    r.cmd("item.set_scale", scale=2)
    r.cmd("item.move", delta=[-64.5, 10])
    r.raw(click=[720, 256])
    r.cmd("item.move", delta=[-111, 75])
    r.raw(click=[745, 385])
    r.cmd("item.move", delta=[0, -20])
    r.key("Escape")
    r.settle()
    r.wait(600)
    r.settle()
    r.park(600, 640)
    r.say("Select several items (drag a box, or Ctrl+A)")
    r.hold(1.4)
    r.drag(322, 222, 853, 568, sec=1.0, approach=0.6)
    r.hold(0.6)
    r.say("Align top")
    r.click(*ALIGN_TOP, sec=0.7)
    r.hold(1.3)
    r.say("Distribute horizontally: equal gaps")
    r.click(*DISTRIBUTE_H, sec=0.5)
    r.hold(1.6)
    r.say("Pages are reordered by dragging")
    r.drag(130, 246, 130, 80, sec=1.2, approach=0.8)
    r.hold(2.4)
    return r


PALETTE = (1057, 625)
PALETTE_ROW = {"kdraft layer colours": 461, "KiCad Default (paper)": 515}
THEME_BUTTON = (1179, 19)


def scene_colours():
    r = Rec("colours", START)
    _open(r, 1)
    _zoom_to_view(r)
    r.say("Layer colours per view or per document")
    r.hold(1.2)
    r.click(*PALETTE, sec=0.7)
    r.hold(0.7)
    r.click(1040, PALETTE_ROW["kdraft layer colours"], sec=0.5)
    r.wait(500)
    r.settle()
    r.hold(2.2)
    r.say("KiCad's own themes, adapted for white paper; or import a theme from KiCad")
    r.click(*PALETTE, sec=0.6)
    r.hold(0.7)
    r.click(1040, PALETTE_ROW["KiCad Default (paper)"], sec=0.5)
    r.wait(500)
    r.settle()
    r.hold(2.2)
    r.say("Light and dark")
    r.click(*THEME_BUTTON, sec=0.9)
    r.wait(500)
    r.settle()
    r.hold(2.4)
    return r


# Net groups: the inspector with the sections above "Nets" folded, so
# that the Nets section is in view at this window height.
NET_MODE = {"Off": (950, 378), "Overlay": (1018, 378), "Highlight": (1086, 378), "All": (1154, 378)}
NET_TICKS_HIGHLIGHT = [(948, 434), (948, 462), (948, 490)]  # with the "Other copper" row
NET_GROUPS_BUTTON = (963, 520)  # in overlay mode
WINDOW_GROUP_3 = (82, 158)
WINDOW_PICK = (471, 88)
WINDOW_CLOSE = (776, 39)
PICK_DONE = (793, 91)
PICK_PADS = [(565, 331), (609, 331), (653, 331)]


def scene_net_groups():
    r = Rec("net-groups", START)
    _open(r, 0)
    r.cmd("netgroup.add", name="USB 5 V", nets=["VBUS", "*USB.VBUS"], label="USB bus power")
    r.cmd("netgroup.add", name="Battery", nets=["+BATT", "VSYS"], label="Li-Po 3.0-4.2 V")
    r.cmd("netgroup.add", name="3V3", nets=["VDD", "*_VDD"], label="3.3 V logic")
    r.cmd("document.set_layer_palette", name="KiCad Default (paper)")
    r.cmd("view.pages_per_layer", reference="new", layers=["F.Cu", "B.Cu"])
    for _ in range(3):
        r.key("PageUp")
    r.key("PageDown")
    r.cmd("legend.add_nets", at=[64, 38], scope="all")
    r.cmd("select.all")
    r.ui("fit_selection")
    r.settle()
    r.wait(800)
    r.settle()
    r.cmd("select.clear")
    r.raw(click=[560, 420])
    r.settle()
    # Fold Layers, View, Scale and rotation, Placement link, Position.
    for y in (594, 412, 284, 204, 136):
        r.raw(click=[960, y])
    r.settle()
    r.ui("clear_toasts")
    r.park(700, 610)

    r.say("Net groups: nets by name, wildcard or net class, each with a colour")
    r.hold(2.0)
    r.say("Highlight: the ticked groups in their colours, other copper grey")
    r.click(*NET_MODE["Highlight"], sec=0.8)
    r.hold(0.6)
    for tick in NET_TICKS_HIGHLIGHT:
        r.click(*tick, sec=0.45)
        r.hold(0.35)
    r.hold(1.6)
    r.say("Overlay: other copper keeps the colour of its layer")
    r.click(*NET_MODE["Overlay"], sec=0.7)
    r.hold(2.4)
    r.say("Net groups...: patterns, net classes, a searchable net list")
    r.click(*NET_GROUPS_BUTTON, sec=0.7)
    r.hold(1.8)
    r.click(*WINDOW_GROUP_3, sec=0.7)
    r.hold(0.5)
    r.say("Pick on canvas: every click on copper adds that net to the group")
    r.click(*WINDOW_PICK, sec=0.7)
    r.hold(0.8)
    for pad in PICK_PADS:
        r.click(*pad, sec=0.6)
        r.hold(0.6)
    r.hold(1.2)
    r.click(*PICK_DONE, sec=0.6)
    r.hold(1.4)
    r.click(*WINDOW_CLOSE, sec=0.5)
    r.say("Linked layer pages show the same groups")
    r.key("PageDown")
    r.cmd("select.all")
    r.ui("fit_selection")
    r.cmd("select.clear")
    r.settle()
    r.wait(600)
    r.settle()
    r.park(700, 610)
    r.hold(2.8)
    return r


def _renders(r):
    """Waits for kicad-cli: `settle` gives up after 30 s, a render may not."""
    for _ in range(4):
        r.settle()
        r.wait(400)
    r.settle()


def scene_kicad_3d():
    r = Rec("kicad-3d", START)
    _open(r, 0)
    r.cmd("page.add", title="3D views")
    r.cmd("item.add_view", kind="render3d")
    _renders(r)
    r.raw(click=[592, 395])
    r.ui("fit_selection")
    _renders(r)
    r.ui("clear_toasts")
    r.show_pointer = False
    r.say("3D views are rendered by KiCad (kicad-cli pcb render)")
    r.hold(2.6)
    r.say("Camera presets: isometric")
    r.cmd("view.set_render3d", preset="isometric")
    _renders(r)
    r.hold(2.6)
    r.say("Camera presets: isometric, bottom side")
    r.cmd("view.set_render3d", preset="isometric_bottom")
    _renders(r)
    r.hold(2.6)
    return r


def scene_kicad_layers():
    r = Rec("kicad-layers", START)
    _open(r, 0)
    r.cmd("view.pages_per_layer")
    r.cmd("document.set_layer_palette", name="KiCad Default (paper)")
    _renders(r)
    for _ in range(12):
        r.key("PageUp")
    r.key("PageDown")
    _renders(r)
    r.ui("clear_toasts")
    r.say("Insert > Layer pages...: one page per copper layer, plotted by KiCad")
    r.hold(2.0)
    for _ in range(3):
        r.key("PageDown")
        _renders(r)
        r.hold(1.3)
    for _ in range(3):
        r.key("PageUp")
    _renders(r)
    r.say("The views are linked: move the first one and the others follow")
    r.hold(0.8)
    r.park(700, 560)
    r.drag(592, 395, 660, 340, sec=1.2, approach=0.7)
    _renders(r)
    r.hold(1.0)
    for _ in range(2):
        r.key("PageDown")
        _renders(r)
        r.hold(1.5)
    return r


# Model views: the inspector of a selected model view.
MV_VIEW = (760, 330)  # the isometric view on the page
MV_ORIENTATION = (1070, 333)
MV_LIST = {"dimetric": (1034, 551), "free": (1022, 578)}
MV_TURN, MV_TILT = (1008, 362), (1090, 362)  # the fields' letters: drag to change
MV_STYLE = {"Lines": (1021, 392), "Dashed": (1071, 392), "Shaded": (1121, 392), "Both": (1171, 392)}


def _scrub(r, x, y, sec_per_step=0.1):
    """One step of a drag on a number field: the view is drawn again."""
    r.pointer = (x, y)
    r.raw(move=[x, y])
    r.settle()
    r.shot(sec_per_step)


def scene_step_views():
    r = Rec("step-views", f"../demo/{MODEL}")
    r.full_palette = True
    r.wait(3000)
    for _ in range(4):  # the first run compiles the kernel
        r.settle()
    r.ui("clear_toasts")
    r.settle()
    r.park(640, 640)
    r.say("kdraft-gui controller-module.step: front, top and right views, an isometric view, overall dimensions")
    r.hold(2.8)
    r.say("Model views are line drawings with the hidden lines removed, from any direction")
    r.click(*MV_VIEW, sec=0.8)
    r.ui("fit_selection")
    r.ui("zoom_out")
    r.settle()
    r.wait(600)
    r.settle()
    r.hold(1.2)
    r.click(*MV_ORIENTATION, sec=0.7)
    r.hold(0.7)
    r.click(*MV_LIST["dimetric"], sec=0.4)
    r.wait(400)
    r.settle()
    r.hold(1.6)
    r.say("Free direction: drag the turn and tilt angles")
    r.click(*MV_ORIENTATION, sec=0.5)
    r.hold(0.5)
    r.click(*MV_LIST["free"], sec=0.4)
    r.wait(400)
    r.settle()
    r.hold(1.0)
    # One degree per pixel: a full turn, the pointer leaving the field
    # towards the lower left (below the view).
    x0, y0 = MV_TURN
    r.move(x0, y0, 0.6)
    r.raw(press=[x0, y0])
    r.shot(0.15, click=True)
    steps = 45
    for k in range(1, steps + 1):
        _scrub(r, x0 - 360 * k / steps, y0 + 290 * min(1.0, 2.2 * k / steps))
    r.raw(release=[x0 - 360, y0 + 290])
    r.settle()
    r.hold(0.8)
    x0, y0 = MV_TILT
    r.move(x0, y0, 0.8)
    r.raw(press=[x0, y0])
    r.shot(0.15, click=True)
    for dx in [*range(4, 49, 4), *range(44, 11, -4)]:
        _scrub(r, x0 + dx, y0, 0.1)
    r.raw(release=[x0 + 12, y0])
    r.settle()
    r.hold(1.0)
    r.say("Hidden lines dashed, or shaded with the parts' colours under the lines")
    for style, sec in [("Dashed", 2.0), ("Both", 2.6)]:
        x, y = MV_STYLE[style]
        r.click(x, y, sec=0.6)
        r.wait(400)
        r.settle()
        r.move(x - 20, y + 62, 0.3)  # off the button, so that it can be read
        r.hold(sec)
    return r


# Section views: the tool and the inspector of a section view (with the
# Placement link group folded, which the scene does before it records).
SV_INSERT, SV_MENU = (193, 19), (242, 135)  # Insert > Section view
SV_LINE = ((455, 208), (706, 208))  # across the front view, 11 mm above the board
SV_PLACE = (575, 590)  # below the top view
SV_OFFSET = (1008, 406)  # the plane offset's letter: 0.1 mm per pixel
SV_SEARCH = (1007, 504)
SV_TICKS = [(936, 537), (936, 565)]  # the two parts found by "cap"
SV_BOTH = (1171, 660)


def scene_section_views():
    r = Rec("section-views", f"../demo/{MODEL}")
    r.full_palette = True
    r.wait(3000)
    for _ in range(4):  # the first run compiles the kernel
        r.settle()
    r.ui("clear_toasts")
    r.settle()
    # Before recording: fold "Placement link" (on the top view, which has
    # one) so that the section's options fit, and zoom to the front and
    # top views with room below them.
    r.raw(click=[540, 348])
    r.settle()
    r.raw(click=[977, 204])
    r.settle()
    r.key("Escape")
    r.settle()
    r.raw(drag=[[428, 263], [577, 528]])
    r.settle()
    r.ui("fit_selection")
    for _ in range(3):
        r.ui("zoom_out")
    r.settle()
    r.wait(600)
    r.settle()
    r.key("Escape")
    r.settle()
    r.park(840, 420)
    r.say("Front and top view of a STEP model. A section view cuts the model open")
    r.hold(2.4)
    r.say("Insert > Section view: click the two ends of the cutting line across a view")
    r.click(*SV_INSERT, sec=0.7)
    r.hold(0.6)
    r.click(*SV_MENU, sec=0.5)
    a, b = SV_LINE
    r.click(*a, sec=0.8)
    r.move(*b, 0.9)
    r.raw(click=list(b))
    r.settle()
    r.shot(0.15, click=True)
    r.say("Then click on the side to look at: the section is placed there")
    r.move(*SV_PLACE, 0.9)
    r.raw(click=list(SV_PLACE))
    r.settle()
    r.wait(500)
    r.settle()
    r.shot(0.15, click=True)
    r.say("Cut faces are hatched, each part its own way; the letters tie the view to its cutting line")
    r.move(840, 560, 0.5)
    r.hold(2.8)
    r.say("Plane offset: drag it to move the cut through the model")
    x0, y0 = SV_OFFSET
    r.move(x0, y0, 0.8)
    r.raw(press=[x0, y0])
    r.shot(0.15, click=True)
    for dx in range(5, 71, 5):
        _scrub(r, x0 + dx, y0, 0.22)
    r.raw(release=[x0 + 70, y0])
    r.settle()
    r.hold(1.8)
    r.say("Parts not cut: screws and pins by convention; here the two capacitors")
    r.click(*SV_SEARCH, sec=0.6)
    r.type("cap")
    r.settle()
    r.hold(0.4)
    for t in SV_TICKS:
        r.click(*t, sec=0.4)
        r.wait(400)
        r.settle()
        r.shot(0.3)
    r.hold(1.8)
    r.say("Shaded: the parts' colours, the cut faces filled and hatched")
    r.click(*SV_BOTH, sec=0.6)
    r.wait(400)
    r.settle()
    r.move(SV_BOTH[0] - 40, SV_BOTH[1] + 50, 0.3)
    r.hold(3.0)
    return r


# Layer views on one page: Insert > Place layer views…
LV_ADD_PAGE = (239, 56)
LV_INSERT, LV_MENU = (193, 19), (270, 106)
LV_PLACE = (496, 573)  # "Place 8 layer views" in the window
LV_PALETTE, LV_COLOURS = (1092, 536), (1064, 592)  # page inspector: "kdraft layer colours"
LV_LAST, LV_FREE = (591, 470), (762, 470)  # the eighth view and the empty ninth cell


def scene_layer_views():
    r = Rec("layer-views", START)
    r.full_palette = True
    _open(r)
    r.park(600, 640)
    r.say("Board layers side by side on one page: add a page, then Insert > Place layer views…")
    r.hold(1.6)
    r.click(*LV_ADD_PAGE, sec=0.8)
    r.settle()
    r.hold(0.6)
    r.click(*LV_INSERT, sec=0.7)
    r.hold(0.6)
    r.click(*LV_MENU, sec=0.5)
    r.settle()
    r.say("All copper layers are preselected; the line above the button says how they will be arranged")
    r.move(LV_PLACE[0] + 150, LV_PLACE[1] - 26, 0.6)
    r.hold(2.4)
    r.click(*LV_PLACE, sec=0.6)
    r.settle()
    r.wait(800)
    r.settle()
    r.key("Escape")
    r.settle()
    r.say("One view per layer, all at one scale, each labelled with its layer")
    r.move(600, 640, 0.4)
    r.hold(2.4)
    r.say("A layer palette gives each layer its colour")
    r.click(*LV_PALETTE, sec=0.8)
    r.hold(0.6)
    r.click(*LV_COLOURS, sec=0.5)
    r.settle()
    r.wait(800)
    r.settle()
    r.move(600, 640, 0.4)
    r.hold(2.2)
    r.say("The views are not linked: move, scale or change one without the others")
    r.drag(*LV_LAST, *LV_FREE, sec=1.2)
    r.settle()
    r.hold(1.0)
    r.ui("fit_selection")
    r.settle()
    r.wait(800)
    r.settle()
    r.move(840, 560, 0.4)
    r.hold(3.0)
    return r



# The BOM scenes use kdraft's own small fixture board, not the demo
# board: its BOM is eight lines, which can be read in a 1200 px frame,
# and two of its parts have no value of their own, which is the case the
# field mapping exists for. Recorded without kicad-cli, so the BOM comes
# from the PCB (with kicad-cli the schematic BOM would be shown, and the
# grouping would be the export's).
BOM_BOARD = "../demo/kicad9-bom.kicad_pcb"
# The inspector, in a 1200 x 760 editor with a BOM table selected.
INS_VALUE_FROM = (1061, 377)
INS_GROUP_MORE = (970, 556)
INS_COLUMNS_MORE = (970, 858)  # after the grouping list grew


def _bom_page(r):
    """Opens the BOM page and zooms to the table."""
    _open(r, 4)
    r.raw(click=[430, 255])
    r.ui("fit_selection")
    r.settle()
    r.wait(600)
    r.settle()
    r.park(640, 650)


def scene_bom_fields():
    r = Rec("bom-fields", BOM_BOARD)
    _bom_page(r)
    r.say("A board without a schematic: the BOM comes from the footprints")
    r.hold(2.0)
    r.say("U1 and U2 have no value of their own, so the VALUE column has gaps")
    r.hold(2.4)
    r.say("Every part field the board carries can fill a built-in column")
    r.click(*INS_VALUE_FROM, sec=0.8)
    r.hold(1.0)
    r.click(INS_VALUE_FROM[0] - 10, INS_VALUE_FROM[1] + 75, sec=0.6)
    r.settle()
    r.hold(2.6)
    r.say("The lines regroup with it: parts that differ in the field are lines of their own")
    r.hold(2.0)
    r.say("A field can be a column of its own")
    r.park(1050, 600)
    r.scroll(-300)
    r.settle()
    r.hold(0.8)
    r.click(968, 518, sec=0.7)
    r.settle()
    r.hold(0.8)
    r.click(927, 631, sec=0.7)
    r.settle()
    r.hold(1.0)
    r.say("...under a heading of your own")
    r.click(1089, 499, sec=0.7)
    r.type("PART NO")
    r.key("Enter")
    r.settle()
    r.hold(0.6)
    r.raw(click=[500, 400])
    r.ui("fit_selection")
    r.settle()
    r.wait(500)
    r.settle()
    r.park(640, 650)
    r.hold(2.6)
    return r


def _inspector_bottom(r):
    """Scrolls the inspector to its end, where the filter chips are."""
    r.park(1050, 600)
    r.scroll(-720, sec=0.7, steps=6)
    r.settle()


def _inspector_top(r):
    r.park(1050, 600)
    r.scroll(720, sec=0.7, steps=6)
    r.settle()


# Inspector scrolled to its end: the chips, and one row higher once the
# table has a filter (the line that says how many lines it shows).
CHIP_SMD, CHIP_THT = (1073, 216), (1137, 197)
SAVE_AS = (1071, 348)


def scene_bom_tables():
    r = Rec("bom-tables", BOM_BOARD)
    _open(r, 4)
    r.raw(click=[430, 255])
    r.ui("fit_selection")
    r.settle()
    r.wait(600)
    r.settle()
    r.park(640, 650)
    r.say("One BOM table can show part of the BOM: the SMD parts")
    _inspector_bottom(r)
    r.click(*CHIP_SMD, sec=0.6)
    r.settle()
    r.hold(1.2)
    r.say("The lines are grouped by mount type now, so no group is counted twice")
    r.hold(2.4)
    r.say("Columns, headings, mapping, grouping and filter are one template")
    _inspector_top(r)
    r.click(*SAVE_AS, sec=0.6)
    r.type("SMD")
    r.key("Enter")
    r.settle()
    r.hold(1.4)
    r.say("A second table takes it, and shows the through-hole parts instead")
    r.ui("fit_page")
    r.cmd("item.add_table", kind="bom", at=[17, 80])
    r.settle()
    r.cmd("bom.apply_template", name="SMD")
    r.settle()
    r.hold(1.0)
    _inspector_bottom(r)
    r.click(*CHIP_THT, sec=0.6)
    r.settle()
    r.hold(1.6)
    r.say("One BOM, two views of it: a part keeps its item number in both")
    r.key("A", mods="ctrl")
    r.ui("fit_selection")
    r.settle()
    r.wait(500)
    r.key("Escape")
    r.settle()
    r.park(600, 650)
    r.hold(3.4)
    return r


SCENES_EXTRA = True

SCENES = {
    "drawing-set": scene_set,
    "bom-fields": scene_bom_fields,
    "bom-tables": scene_bom_tables,
    "annotate": scene_annotate,
    "arrange": scene_arrange,
    "colours": scene_colours,
    "net-groups": scene_net_groups,
    "step-views": scene_step_views,
    "section-views": scene_section_views,
    "layer-views": scene_layer_views,
    "kicad-3d": scene_kicad_3d,
    "kicad-layers": scene_kicad_layers,
}


# --- recording ---------------------------------------------------------------


def gui_binary():
    env = os.environ.get("KDRAFT_GUI")
    if env:
        return Path(env)
    exe = ".exe" if os.name == "nt" else ""
    for profile in ("release", "debug"):
        p = ROOT / "target" / profile / f"kdraft-gui{exe}"
        if p.exists():
            return p
    sys.exit("kdraft-gui not built: cargo build --release -p kdraft-ui")


def prepare(work):
    """An empty scene folder, and the demo project next to it in demo/.

    A demo/ folder that is already there is used as it is, so the complete
    KiCad project (schematic, 3D models) can be put there for the scenes
    that run kicad-cli.
    """
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True)
    demo = work.parent / "demo"
    demo.mkdir(parents=True, exist_ok=True)
    shutil.copy(ROOT / "fixtures" / "step" / MODEL, demo / MODEL)
    # kdraft's own board for the BOM scenes.
    shutil.copy(ROOT / "fixtures" / "kicad9-bom.kicad_pcb", demo / "kicad9-bom.kicad_pcb")
    if (demo / f"{BOARD}.kicad_pcb").exists():
        return
    for ext in ("kicad_pcb", "kicad_pro"):
        src = DEMO / f"royalblue54L_feather__{BOARD}.{ext}"
        if not src.exists():
            sys.exit(f"{src} is missing: run scripts/fetch-fixtures.sh")
        shutil.copy(src, demo / f"{BOARD}.{ext}")


def emit(rec, work):
    (work / "steps.json").write_text(json.dumps(rec.steps))
    meta = {"start": rec.start, "size": [W, H], "frames": rec.frames, "full_palette": rec.full_palette}
    (work / "frames.json").write_text(json.dumps(meta, indent=1))


def capture(rec, work, extra):
    cmd = [
        str(gui_binary()),
        "--screenshot",
        "last.png",
        "--size",
        f"{W}x{H}",
        "--theme",
        "light",
        "--settings",
        "settings.json",
        "--script",
        "steps.json",
        *extra,
        rec.start,
    ]
    subprocess.run(cmd, cwd=work, check=True)


def assemble(work, out, only=None):
    from PIL import Image, ImageDraw, ImageFont

    meta = json.loads((work / "frames.json").read_text())
    font = ImageFont.truetype(str(ROOT / "assets/fonts/IBMPlexSans-Regular.ttf"), 17)
    done = work / "out"
    done.mkdir(exist_ok=True)
    lines = ["ffconcat version 1.0"]
    last = None
    for i, f in enumerate(meta["frames"]):
        if only is not None and i not in only:
            continue
        src = Image.open(work / f["file"]).convert("RGB")
        if src.size != (W, H):
            src = src.resize((W, H), Image.LANCZOS)
        im = Image.new("RGB", (W, H + BAR), (27, 31, 40))
        im.paste(src, (0, 0))
        d = ImageDraw.Draw(im, "RGBA")
        if f["pointer"]:
            x, y = f["pointer"]
            if f["click"]:
                d.ellipse([x - 13, y - 13, x + 13, y + 13], fill=(37, 99, 235, 70), outline=(37, 99, 235, 230), width=2)
            pts = [(x + px * 1.15, y + py * 1.15) for px, py in CURSOR]
            d.polygon(pts, fill=(255, 255, 255, 255))
            d.line(pts + [pts[0]], fill=(20, 20, 20, 255), width=2, joint="curve")
        if f["caption"]:
            d.text((16, H + BAR / 2), f["caption"], font=font, fill=(240, 242, 246, 255), anchor="lm")
        name = f"p{i:04d}.png"
        im.save(done / name)
        lines += [f"file {name}", f"duration {f['sec']:.3f}"]
        last = name
    if only is not None:
        return
    lines.append(f"file {last}")  # the concat demuxer needs the last file twice
    (done / "frames.txt").write_text("\n".join(lines) + "\n")
    out.parent.mkdir(parents=True, exist_ok=True)
    gen = "max_colors=256:stats_mode=full" if meta.get("full_palette") else "max_colors=160:stats_mode=diff"
    vf = f"split[a][b];[a]palettegen={gen}[p];[b][p]paletteuse=dither=none:diff_mode=rectangle"
    subprocess.run(
        ["ffmpeg", "-loglevel", "error", "-y", "-f", "concat", "-i", "frames.txt",
         "-vf", vf, "-fps_mode", "vfr", "-loop", "0", str(out.resolve())],
        cwd=done,
        check=True,
    )
    secs = sum(f["sec"] for f in meta["frames"])
    print(f"{out}: {len(meta['frames'])} frames, {secs:.1f} s, {out.stat().st_size / 1e6:.2f} MB")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("scenes", nargs="*", help=f"from {', '.join(SCENES)}; default: those not named kicad-*")
    ap.add_argument("--work", default=str(ROOT / "target" / "readme-gifs"), help="scratch folder")
    ap.add_argument("--out", default=str(ROOT / "docs" / "img"), help="where the GIFs go")
    ap.add_argument("--emit", metavar="DIR", help="only write the scripts and frame lists into DIR/<scene>/")
    ap.add_argument("--assemble", metavar="DIR", help="only build GIFs from frames captured in DIR/<scene>/")
    ap.add_argument("--fake-kicad", metavar="DIR", help="pass --fake-kicad DIR to the editor (rehearsal only)")
    ap.add_argument("--peek", metavar="N,N,...", help="only post-process these frame numbers, no GIF")
    a = ap.parse_args()
    names = a.scenes or [n for n in SCENES if not n.startswith("kicad-")]
    for n in names:
        if n not in SCENES:
            sys.exit(f"unknown scene {n}; there are: {', '.join(SCENES)}")
    for n in names:
        rec = SCENES[n]()
        if a.emit:
            work = Path(a.emit) / n
            work.mkdir(parents=True, exist_ok=True)
            emit(rec, work)
            continue
        if a.assemble:
            work = Path(a.assemble) / n
            emit(rec, work)
        else:
            work = Path(a.work) / n
            prepare(work)
            emit(rec, work)
            capture(rec, work, ["--fake-kicad", a.fake_kicad] if a.fake_kicad else [])
        only = {int(x) for x in a.peek.split(",")} if a.peek else None
        assemble(work, Path(a.out) / f"{n}.gif", only)


if __name__ == "__main__":
    main()
