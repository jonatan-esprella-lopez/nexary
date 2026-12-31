const n = 5000000, composite = new Array(n + 1).fill(false);
let count = 0;
for (let p = 2; p <= n; p++) {
  if (!composite[p]) {
    count++;
    for (let m = p * p; m <= n; m += p) composite[m] = true;
  }
}
console.log(count);
