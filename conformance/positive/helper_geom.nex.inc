// Reusable helper module imported by 07_struct_and_import.nex
struct Point {
    x: i64,
    y: i64,
}

fn manhattan(p: Point) -> i64 {
    return p.x + p.y;
}
