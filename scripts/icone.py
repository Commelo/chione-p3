"""Gera o ícone do app: o display redondo, com o anel vermelho da Commelo
e um floco de neve no centro (Chione é a deusa grega da neve).

Uso: python scripts/icone.py
Grava assets/icone.ico (arquivo do Windows, vários tamanhos), assets/icone.png
(256 px, para o README) e assets/icone-32.rgba e assets/icone-64.rgba (pixels
crus, embutidos na bandeja e na janela).
"""

import math
from pathlib import Path

from PIL import Image, ImageDraw

ASSETS = Path(__file__).resolve().parent.parent / "assets"
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SCALE = 8  # o desenho é feito maior e reduzido, para as bordas saírem lisas

DISC = (14, 14, 18, 255)
RING_TOP = (239, 68, 68)
RING_BOTTOM = (153, 27, 27)
FLAKE = (245, 245, 247, 255)


def draw(size: int) -> Image.Image:
    side = size * SCALE
    center = side / 2
    image = Image.new("RGBA", (side, side), (0, 0, 0, 0))

    # O anel: um degradê de cima para baixo, recortado em forma de disco.
    gradient = Image.new("RGBA", (side, side))
    pixels = ImageDraw.Draw(gradient)
    for y in range(side):
        t = y / (side - 1)
        color = tuple(round(a + (b - a) * t) for a, b in zip(RING_TOP, RING_BOTTOM))
        pixels.line([(0, y), (side, y)], fill=color + (255,))
    mask = Image.new("L", (side, side), 0)
    edge = side * 0.02
    ImageDraw.Draw(mask).ellipse([edge, edge, side - edge, side - edge], fill=255)
    image.paste(gradient, (0, 0), mask)

    # A tela: um disco escuro por dentro do anel. Nos tamanhos pequenos o
    # anel fica mais grosso, para continuar visível.
    ring = side * (0.15 if size <= 24 else 0.115)
    canvas = ImageDraw.Draw(image)
    canvas.ellipse([edge + ring, edge + ring, side - edge - ring, side - edge - ring], fill=DISC)

    # O floco: três traços cruzados; nos tamanhos maiores, com os galhos.
    arm = side * (0.25 if size <= 24 else 0.27)
    width = max(1, round(side * (0.085 if size <= 24 else 0.055)))
    for step in range(6):
        angle = math.radians(90 + step * 60)
        dx, dy = math.cos(angle), -math.sin(angle)
        tip = (center + dx * arm, center + dy * arm)
        canvas.line([(center, center), tip], fill=FLAKE, width=width)
        canvas.ellipse([tip[0] - width / 2, tip[1] - width / 2, tip[0] + width / 2, tip[1] + width / 2], fill=FLAKE)
        if size >= 40:
            base = (center + dx * arm * 0.58, center + dy * arm * 0.58)
            for turn in (-50, 50):
                side_angle = angle + math.radians(turn)
                end = (base[0] + math.cos(side_angle) * arm * 0.32, base[1] - math.sin(side_angle) * arm * 0.32)
                canvas.line([base, end], fill=FLAKE, width=max(1, round(width * 0.8)))
    return image.resize((size, size), Image.LANCZOS)


def main() -> None:
    ASSETS.mkdir(exist_ok=True)
    images = {size: draw(size) for size in SIZES}
    images[256].save(ASSETS / "icone.ico", format="ICO", append_images=[images[s] for s in SIZES[:-1]],
                     sizes=[(s, s) for s in SIZES])
    images[256].save(ASSETS / "icone.png")
    for size in (32, 64):
        (ASSETS / f"icone-{size}.rgba").write_bytes(images[size].tobytes())
    print("ícone gravado em", ASSETS)


if __name__ == "__main__":
    main()
