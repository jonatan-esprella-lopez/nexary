fn matrix(n: usize, seed: i64) -> Vec<i64> { (0..(n * n) as i64).map(|i| (i * seed) % 100).collect() }
fn main() {
    let n = std::hint::black_box(200);
    let (a, b, mut c) = (matrix(n, 7), matrix(n, 13), vec![0i64; n * n]);
    for i in 0..n { for k in 0..n {
        let x = a[i * n + k];
        for j in 0..n { c[i * n + j] += x * b[k * n + j]; }
    } }
    println!("{}", c.iter().sum::<i64>());
}
