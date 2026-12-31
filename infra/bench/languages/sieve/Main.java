public class Main {
    public static void main(String[] a) {
        int n = 5000000, count = 0;
        boolean[] composite = new boolean[n + 1];
        for (int p = 2; p <= n; p++) {
            if (!composite[p]) {
                count++;
                for (long m = (long) p * p; m <= n; m += p) composite[(int) m] = true;
            }
        }
        System.out.println(count);
    }
}
