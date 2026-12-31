"""Dibuja assets/rendimiento-{claro,oscuro}.svg con las medianas publicadas en COMPARATIVA.md."""
from pathlib import Path

LANGS = ["NEXARY", "C", "Rust", "Java", "Node.js", "Python"]
DATA = [
    ("Arranque", [15, 15, 14, 142, 98, 125]),
    ("Recursión · fib(35)", [69, 69, 47, 176, 231, 2155]),
    ("Criba de primos · 5 M", [45, 34, 37, 164, 266, 1226]),
    ("Matrices · 200×200", [20, 17, 25, 154, 127, 1616]),
    ("Ordenar · 1 M", [71, 205, 59, 362, 1577, 1294]),
    ("Contar palabras · 1 M", [793, 136, 294, 270, 219, 771]),
]
THEMES = {
    "claro": dict(bg="#F5F5FC", card="#FFFFFF", edge="#E2E8F0", ink="#0B1026", soft="#4B5470", hero="#6C3BFF", bar="#B4BCCD"),
    "oscuro": dict(bg="#0B1026", card="#131A38", edge="#26305A", ink="#FFFFFF", soft="#B9C2DA", hero="#A78BFA", bar="#56618A"),
}
FONT = "Manrope, 'Segoe UI', system-ui, -apple-system, sans-serif"
W, CW, CH, GAP, TOP = 960, 288, 222, 24, 96
OUT = Path(__file__).resolve().parents[3] / "assets"

for theme, c in THEMES.items():
    height = TOP + 2 * CH + GAP + 56
    o = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {height}" width="{W}" height="{height}" role="img" font-family="{FONT}">',
        "<title>Tiempo de ejecución de NEXARY, C, Rust, Java, Node.js y Python en seis programas</title>",
        f'<rect width="{W}" height="{height}" rx="20" fill="{c["bg"]}"/>',
        f'<text x="24" y="44" font-size="22" font-weight="700" fill="{c["ink"]}">Cerca de C y Rust en cálculo, por detrás en mapas de texto</text>',
        f'<text x="24" y="70" font-size="14" fill="{c["soft"]}">Milisegundos, arranque incluido. Más corto es mejor. Cada panel tiene su propia escala.</text>',
    ]
    for i, (name, values) in enumerate(DATA):
        x, y = 24 + (i % 3) * (CW + GAP), TOP + (i // 3) * (CH + GAP)
        o.append(f'<rect x="{x}" y="{y}" width="{CW}" height="{CH}" rx="12" fill="{c["card"]}" stroke="{c["edge"]}"/>')
        o.append(f'<text x="{x + 16}" y="{y + 28}" font-size="15" font-weight="700" fill="{c["ink"]}">{name}</text>')
        for j, (lang, v) in enumerate(zip(LANGS, values)):
            by, hero = y + 46 + j * 28, j == 0
            w = max(3, 148 * v / max(values))
            r = min(4, w / 2)
            weight = 700 if hero else 400
            o.append(f'<text x="{x + 16}" y="{by + 13}" font-size="13" font-weight="{weight}" fill="{c["ink"] if hero else c["soft"]}">{lang}</text>')
            o.append(f'<path d="M{x + 78} {by}h{w - r:.1f}q{r:.1f} 0 {r:.1f} {r:.1f}v{16 - 2 * r:.1f}q0 {r:.1f} -{r:.1f} {r:.1f}h-{w - r:.1f}z" fill="{c["hero"] if hero else c["bar"]}"/>')
            o.append(f'<text x="{x + 84 + w:.1f}" y="{by + 13}" font-size="13" font-weight="{weight}" fill="{c["ink"]}">{v}</text>')
    o.append(f'<text x="24" y="{height - 22}" font-size="12" fill="{c["soft"]}">Mediana de 9 ejecuciones en un PC con Windows 11, 2026-12-31. C, Rust y NEXARY con optimización de nivel 2.</text></svg>')
    (OUT / f"rendimiento-{theme}.svg").write_text("\n".join(o) + "\n", encoding="utf-8", newline="\n")
