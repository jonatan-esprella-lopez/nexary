/* C has no standard map: this is a small open-addressing table with FNV-1a. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define SLOTS 16384
static struct { char *key; int64_t value; } table[SLOTS];
static size_t used;
static int64_t *slot(const char *key) {
    uint64_t h = 14695981039346656037ull;
    for (const char *p = key; *p; p++) h = (h ^ (unsigned char)*p) * 1099511628211ull;
    size_t i = h % SLOTS;
    while (table[i].key && strcmp(table[i].key, key) != 0) i = (i + 1) % SLOTS;
    if (!table[i].key) {
        size_t size = strlen(key) + 1;
        if (!(table[i].key = malloc(size))) exit(1);
        memcpy(table[i].key, key, size);
        used++;
    }
    return &table[i].value;
}
int main(void) {
    char key[32];
    for (int64_t i = 0; i < 1000000; i++) {
        snprintf(key, sizeof key, "w%lld", (long long)((i * 7919) % 5000));
        ++*slot(key);
    }
    size_t total = used;
    printf("%zu\n%lld\n", total, (long long)*slot("w42"));
    return 0;
}
