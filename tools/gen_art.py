"""Generate Player's README banner.

Drawn from scratch in the project's blue identity: no screenshots, no stock
assets. The interface artwork is deliberately not generated here — it waits for
the owner's reference before anything is drawn.

Translucent shapes are drawn on their own layer and composited, because
ImageDraw on an RGBA image replaces pixels (alpha included) instead of blending.
"""

import os

from PIL import Image, ImageDraw, ImageFilter, ImageFont

OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "docs", "images")

NAVY_DARK = (7, 18, 34)
BLUE = (27, 111, 232)
BLUE_LIGHT = (96, 165, 250)
BLUE_PALE = (187, 212, 255)
WHITE = (255, 255, 255)
PANEL = (13, 21, 33)
PANEL_TOP = (19, 32, 51)
MUTED = (120, 140, 168)

BOLD = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
REGULAR = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"


def font(path, size):
    return ImageFont.truetype(path, size)


def vertical_gradient(size, top, bottom):
    width, height = size
    strip = Image.new("RGB", (1, height))
    pixels = strip.load()
    for y in range(height):
        t = y / max(1, height - 1)
        pixels[0, y] = tuple(int(top[i] + (bottom[i] - top[i]) * t) for i in range(3))
    return strip.resize(size, Image.BILINEAR)


def glow(size, center, radius, color, strength=110):
    layer = Image.new("RGBA", size, (0, 0, 0, 0))
    x, y = center
    ImageDraw.Draw(layer).ellipse(
        [x - radius, y - radius, x + radius, y + radius], fill=color + (strength,)
    )
    return layer.filter(ImageFilter.GaussianBlur(radius / 2.2))


def grid(size, step, color, alpha):
    layer = Image.new("RGBA", size, (0, 0, 0, 0))
    draw = ImageDraw.Draw(layer)
    width, height = size
    for x in range(0, width, step):
        draw.line([(x, 0), (x, height)], fill=color + (alpha,), width=1)
    for y in range(0, height, step):
        draw.line([(0, y), (width, y)], fill=color + (alpha,), width=1)
    return layer


def play_glyph(draw, center, radius, fill):
    x, y = center
    draw.polygon(
        [
            (x - radius * 0.42, y - radius * 0.62),
            (x - radius * 0.42, y + radius * 0.62),
            (x + radius * 0.66, y),
        ],
        fill=fill,
    )


def layer_of(size):
    layer = Image.new("RGBA", size, (0, 0, 0, 0))
    return layer, ImageDraw.Draw(layer)


def banner(path, scale=2):
    width, height = 1200 * scale, 380 * scale
    canvas = vertical_gradient((width, height), NAVY_DARK, (13, 44, 92)).convert("RGBA")
    canvas.alpha_composite(glow((width, height), (int(width * 0.85), int(height * 0.18)), int(width * 0.34), BLUE, 120))
    canvas.alpha_composite(glow((width, height), (int(width * 0.08), int(height * 1.0)), int(width * 0.28), (32, 90, 190), 80))
    canvas.alpha_composite(grid((width, height), 40 * scale, (120, 170, 255), 12))

    # play badge, translucent ring composited properly
    cx, cy, r = int(width * 0.865), int(height * 0.5), int(height * 0.27)
    badge, badge_draw = layer_of((width, height))
    badge_draw.ellipse([cx - r, cy - r, cx + r, cy + r], fill=WHITE + (16,))
    badge_draw.ellipse(
        [cx - r + 10 * scale, cy - r + 10 * scale, cx + r - 10 * scale, cy + r - 10 * scale],
        outline=BLUE_LIGHT + (170,),
        width=3 * scale,
    )
    play_glyph(badge_draw, (cx + 6 * scale, cy), r * 0.6, BLUE_LIGHT)
    canvas.alpha_composite(badge)

    draw = ImageDraw.Draw(canvas)
    draw.text((80 * scale, 88 * scale), "Player", font=font(BOLD, 104 * scale), fill=WHITE)
    draw.text(
        (84 * scale, 212 * scale),
        "A media player for Windows and Android",
        font=font(REGULAR, 30 * scale),
        fill=BLUE_PALE,
    )
    draw.text(
        (84 * scale, 252 * scale),
        "written in Rust, with live captions",
        font=font(REGULAR, 26 * scale),
        fill=(150, 185, 235),
    )

    chips = ["Rust", "egui", "FFmpeg", "Live captions"]
    chip_layer, chip_draw = layer_of((width, height))
    x, y = 84 * scale, 306 * scale
    for label in chips:
        text_font = font(REGULAR, 21 * scale)
        text_width = chip_draw.textlength(label, font=text_font)
        pad_x, pad_y = 18 * scale, 10 * scale
        box = [x, y, x + text_width + pad_x * 2, y + 26 * scale + pad_y * 2]
        chip_draw.rounded_rectangle(
            box,
            radius=22 * scale,
            fill=(20, 46, 86, 150),
            outline=(80, 140, 225, 200),
            width=2 * scale,
        )
        chip_draw.text((x + pad_x, y + pad_y), label, font=text_font, fill=BLUE_PALE)
        x = box[2] + 12 * scale
    canvas.alpha_composite(chip_layer)

    draw = ImageDraw.Draw(canvas)
    draw.text(
        (width - 230 * scale, height - 44 * scale),
        "Player · 2026",
        font=font(REGULAR, 18 * scale),
        fill=(140, 175, 225),
    )
    canvas.convert("RGB").save(path, quality=95)


if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    banner(f"{OUT}/banner.png")
    print("written")
