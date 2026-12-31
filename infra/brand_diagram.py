"""Dibuja assets/arquitectura-{claro,oscuro}.svg: el recorrido de un programa .nex por el compilador."""
from pathlib import Path

THEMES = {
    "claro": dict(bg="#F5F5FC", card="#FFFFFF", edge="#CBD3E3", ink="#0B1026", soft="#4B5470", line="#6C3BFF"),
    "oscuro": dict(bg="#0B1026", card="#131A38", edge="#33406F", ink="#FFFFFF", soft="#B9C2DA", line="#A78BFA"),
}
FONT = "Manrope, 'Segoe UI', system-ui, -apple-system, sans-serif"
W, H, BH = 960, 372, 60
# x, y, ancho, título, detalle, destacado
BOXES = {
    "src": (24, 156, 136, "Código .nex", "tu programa", True),
    "syn": (196, 156, 136, "Sintaxis", "lee y ordena", False),
    "sem": (368, 156, 168, "Tipos y permisos", "también efectos", False),
    "mir": (572, 156, 136, "Código común", "se optimiza", False),
    "ver": (352, 284, 200, "Demostrador", "contratos y contraejemplos", True),
    "rust": (752, 24, 184, "Rust seguro", "nativo, todo el lenguaje", False),
    "clif": (752, 112, 184, "Cranelift", "nativo, compila antes", False),
    "wasm": (752, 200, 184, "WebAssembly", "sin dependencias", False),
    "eval": (752, 288, 184, "Intérprete", "pruebas y consola", False),
}
LINKS = [("src", "syn"), ("syn", "sem"), ("sem", "mir"), ("mir", "rust"), ("mir", "clif"), ("mir", "wasm"), ("mir", "eval")]
OUT = Path(__file__).resolve().parents[1] / "assets"

for theme, c in THEMES.items():
    o = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" font-family="{FONT}">',
        "<title>Recorrido de un programa por el compilador de NEXARY</title>",
        f'<defs><marker id="f" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="7" markerHeight="7" orient="auto"><path d="M0 0L8 4L0 8z" fill="{c["line"]}"/></marker></defs>',
        f'<rect width="{W}" height="{H}" rx="20" fill="{c["bg"]}"/>',
        f'<g fill="none" stroke="{c["line"]}" stroke-width="2" marker-end="url(#f)">',
    ]
    for a, b in LINKS:
        x1, y1 = BOXES[a][0] + BOXES[a][2], BOXES[a][1] + BH / 2
        x2, y2 = BOXES[b][0] - 3, BOXES[b][1] + BH / 2
        m = (x1 + x2) / 2
        o.append(f'<path d="M{x1} {y1:.0f}' + (f'H{x2}"/>' if y1 == y2 else f'C{m:.0f} {y1:.0f} {m:.0f} {y2:.0f} {x2} {y2:.0f}"/>'))
    o.append(f'<path d="M452 {156 + BH}V281"/></g>')
    for x, y, w, title, detail, hero in BOXES.values():
        fill, edge, ink, soft = ("#6C3BFF", "#6C3BFF", "#FFFFFF", "#EDE7FF") if hero else (c["card"], c["edge"], c["ink"], c["soft"])
        o.append(f'<rect x="{x}" y="{y}" width="{w}" height="{BH}" rx="12" fill="{fill}" stroke="{edge}"/>')
        o.append(f'<text x="{x + w / 2:.0f}" y="{y + 27}" text-anchor="middle" font-size="15" font-weight="700" fill="{ink}">{title}</text>')
        o.append(f'<text x="{x + w / 2:.0f}" y="{y + 46}" text-anchor="middle" font-size="12.5" fill="{soft}">{detail}</text>')
    (OUT / f"arquitectura-{theme}.svg").write_text("\n".join(o) + "\n</svg>\n", encoding="utf-8", newline="\n")
