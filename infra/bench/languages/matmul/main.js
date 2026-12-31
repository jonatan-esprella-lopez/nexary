const matrix = (n, seed) => Array.from({ length: n * n }, (_, i) => (i * seed) % 100);
const n = 200, a = matrix(n, 7), b = matrix(n, 13), c = matrix(n, 0);
for (let i = 0; i < n; i++) for (let k = 0; k < n; k++) {
  const x = a[i * n + k];
  for (let j = 0; j < n; j++) c[i * n + j] += x * b[k * n + j];
}
console.log(c.reduce((s, v) => s + v, 0));
