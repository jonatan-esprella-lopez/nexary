public class Main {
    public static void main(String[] a) {
        long seed = 42;
        long[] xs = new long[1000000];
        for (int i = 0; i < xs.length; i++) { seed = (seed * 1103515245L + 12345) % 2147483648L; xs[i] = seed; }
        java.util.Arrays.sort(xs);
        System.out.println(xs[0]);
        System.out.println(xs[500000]);
    }
}
