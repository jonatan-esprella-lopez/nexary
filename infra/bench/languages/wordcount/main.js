const counts = new Map();
for (let i = 0; i < 1000000; i++) {
  const key = "w" + ((i * 7919) % 5000);
  counts.set(key, (counts.get(key) ?? 0) + 1);
}
console.log(counts.size);
console.log(counts.get("w42"));
