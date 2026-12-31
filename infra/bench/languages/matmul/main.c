#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
static int64_t *matrix(int64_t n, int64_t seed) {
    int64_t *m = malloc((size_t)(n * n) * sizeof *m);
    if (!m) exit(1);
    for (int64_t i = 0; i < n * n; i++) m[i] = (i * seed) % 100;
    return m;
}
int main(void) {
    volatile int64_t size = 200;
    int64_t n = size, sum = 0;
    int64_t *a = matrix(n, 7), *b = matrix(n, 13), *c = calloc((size_t)(n * n), sizeof *c);
    if (!c) return 1;
    for (int64_t i = 0; i < n; i++)
        for (int64_t k = 0; k < n; k++) {
            int64_t x = a[i * n + k];
            for (int64_t j = 0; j < n; j++) c[i * n + j] += x * b[k * n + j];
        }
    for (int64_t i = 0; i < n * n; i++) sum += c[i];
    printf("%lld\n", (long long)sum);
    free(a); free(b); free(c);
    return 0;
}
