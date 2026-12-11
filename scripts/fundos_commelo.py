# Gera os fundos animados da Commelo para o display: um anel tracejado
# vermelho girando, com o nome, com o </> da logo ou vazio no centro.
#
# Uso, na raiz do repositório (precisa do Pillow):
#   python scripts/fundos_commelo.py "Commelo nome.gif" assets/fonts/Outfit-Bold.ttf nome
#   python scripts/fundos_commelo.py "Commelo.gif"      assets/fonts/Outfit-Bold.ttf codigo
#   python scripts/fundos_commelo.py "Commelo arco.gif" assets/fonts/Outfit-Bold.ttf nada
#
# Junto de cada GIF sai um "-previa.png" ampliado, para conferir a olho.
# O fundo é preto puro: o que fica quase preto aparece como sujeira no display.
import sys
from PIL import Image, ImageDraw, ImageFont

OUT, FONT, CENTER = sys.argv[1], sys.argv[2], sys.argv[3]  # CENTER: nome, codigo ou nada
SIZE, SS = 240, 4                 # tamanho final e fator de superamostragem
RED, WHITE = (255, 25, 25), (255, 255, 255)
DASHES, FRAMES, DELAY = 24, 6, 30  # o anel se repete a cada 15 graus
# O anel com o nome é um pouco menor; os outros dois repetem o tamanho dos antigos.
RADIUS, STROKE, FILL = (108 if CENTER == "nome" else 112), 9, 0.60

def frame(step):
    big = SIZE * SS
    img = Image.new("RGB", (big, big), (0, 0, 0))
    draw = ImageDraw.Draw(img)
    c, r = big / 2, RADIUS * SS
    box = [c - r, c - r, c + r, c + r]
    turn = 360 / DASHES
    offset = turn * step / FRAMES
    for i in range(DASHES):
        start = i * turn + offset
        draw.arc(box, start, start + turn * FILL, fill=RED, width=STROKE * SS)
    if CENTER == "nome":
        # COMMELO com o espaçamento apertado da logo (-1,2 em corpo 42).
        size = 34 * SS
        font = ImageFont.truetype(FONT, size)
        gap = -1.2 / 42 * size
        widths = [draw.textlength(ch, font=font) for ch in "COMMELO"]
        total = sum(widths) + gap * 6
        top, bottom = font.getbbox("COMMELO")[1], font.getbbox("COMMELO")[3]
        x, y = c - total / 2, c - (top + bottom) / 2
        for ch, w in zip("COMMELO", widths):
            draw.text((x, y), ch, font=font, fill=WHITE)
            x += w + gap
    elif CENTER == "codigo":
        # O </> da logo, com o desenho do logo.svg (centro em 50,50).
        k = 2.2 * SS  # o </> com 110 pixels de largura, como no fundo antigo
        pt = lambda x, y: (c + (x - 50) * k, c + (y - 50) * k)
        w = int(5 * k)
        for path in ([(35, 40), (25, 50), (35, 60)], [(54, 35), (46, 65)], [(65, 40), (75, 50), (65, 60)]):
            pts = [pt(*p) for p in path]
            draw.line(pts, fill=RED, width=w, joint="curve")
            for x, y in pts:  # pontas e quinas arredondadas
                draw.ellipse([x - w / 2, y - w / 2, x + w / 2, y + w / 2], fill=RED)
    small = img.resize((SIZE, SIZE), Image.BOX)
    # O que é quase preto vira preto, para o fundo ficar limpo no display.
    px = small.load()
    for yy in range(SIZE):
        for xx in range(SIZE):
            if max(px[xx, yy]) < 28:
                px[xx, yy] = (0, 0, 0)
    return small

frames = [frame(i) for i in range(FRAMES)]
# Uma paleta só para todos os quadros, sem pontilhado.
sheet = Image.new("RGB", (SIZE * FRAMES, SIZE))
for i, f in enumerate(frames):
    sheet.paste(f, (i * SIZE, 0))
palette = sheet.quantize(colors=128, method=Image.MEDIANCUT, dither=Image.NONE)
out = [f.quantize(palette=palette, dither=Image.NONE) for f in frames]
out[0].save(OUT, save_all=True, append_images=out[1:], duration=DELAY, loop=0, disposal=1, optimize=False)
frames[0].resize((480, 480), Image.NEAREST).save(OUT.replace(".gif", "-previa.png"))
