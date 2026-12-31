fn primes(n: usize) -> usize {
    let mut composite = vec![false; n + 1];
    let mut count = 0;
    for p in 2..=n {
        if !composite[p] {
            count += 1;
            let mut m = p * p;
            while m <= n { composite[m] = true; m += p; }
        }
    }
    count
}
fn main() { println!("{}", primes(5_000_000)); }
