// The product exceeds 2^53, so it is split to stay exact.
let seed = 42;
const xs = [];
for (let i = 0; i < 1000000; i++) {
  const hi = Math.floor(seed / 65536), lo = seed % 65536;
  seed = (((hi * 1103515245) % 32768) * 65536 + lo * 1103515245 + 12345) % 2147483648;
  xs.push(seed);
}
xs.sort((a, b) => a - b);
console.log(xs[0]);
console.log(xs[500000]);
