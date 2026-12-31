def primes(n):
    composite = [False] * (n + 1)
    count = 0
    for p in range(2, n + 1):
        if not composite[p]:
            count += 1
            for m in range(p * p, n + 1, p):
                composite[m] = True
    return count
print(primes(5000000))
