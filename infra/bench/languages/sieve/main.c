#include <stdio.h>
#include <stdlib.h>
int main(void) {
    size_t n = 5000000, count = 0;
    unsigned char *composite = calloc(n + 1, 1);
    if (!composite) return 1;
    for (size_t p = 2; p <= n; p++) {
        if (composite[p]) continue;
        count++;
        for (size_t m = p * p; m <= n; m += p) composite[m] = 1;
    }
    printf("%zu\n", count);
    free(composite);
    return 0;
}
