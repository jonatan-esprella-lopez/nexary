#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
static int compare(const void *a, const void *b) {
    int64_t x = *(const int64_t *)a, y = *(const int64_t *)b;
    return (x > y) - (x < y);
}
int main(void) {
    size_t n = 1000000;
    int64_t seed = 42, *xs = malloc(n * sizeof *xs);
    if (!xs) return 1;
    for (size_t i = 0; i < n; i++) xs[i] = seed = (seed * 1103515245 + 12345) % 2147483648LL;
    qsort(xs, n, sizeof *xs, compare);
    printf("%lld\n%lld\n", (long long)xs[0], (long long)xs[n / 2]);
    free(xs);
    return 0;
}
