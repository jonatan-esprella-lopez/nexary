def matrix(n, seed):
    return [(i * seed) % 100 for i in range(n * n)]
def total(n):
    a, b, c = matrix(n, 7), matrix(n, 13), [0] * (n * n)
    for i in range(n):
        for k in range(n):
            x = a[i * n + k]
            for j in range(n):
                c[i * n + j] += x * b[k * n + j]
    return sum(c)
print(total(200))
