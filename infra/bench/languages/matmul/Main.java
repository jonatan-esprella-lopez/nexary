public class Main {
    static long[] matrix(int n, long seed) {
        long[] m = new long[n * n];
        for (int i = 0; i < m.length; i++) m[i] = (i * seed) % 100;
        return m;
    }
    public static void main(String[] args) {
        int n = 200;
        long[] a = matrix(n, 7), b = matrix(n, 13), c = new long[n * n];
        for (int i = 0; i < n; i++) for (int k = 0; k < n; k++) {
            long x = a[i * n + k];
            for (int j = 0; j < n; j++) c[i * n + j] += x * b[k * n + j];
        }
        long total = 0;
        for (long v : c) total += v;
        System.out.println(total);
    }
}
