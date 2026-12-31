fn main() {
    let mut seed = 42i64;
    let mut xs: Vec<i64> = (0..1_000_000).map(|_| { seed = (seed * 1103515245 + 12345) % 2147483648; seed }).collect();
    xs.sort();
    println!("{}\n{}", xs[0], xs[500_000]);
}
