counts = {}
for i in range(1000000):
    key = "w" + str((i * 7919) % 5000)
    counts[key] = counts.get(key, 0) + 1
print(len(counts))
print(counts["w42"])
