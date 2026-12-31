import java.util.HashMap;
public class Main {
    public static void main(String[] a) {
        HashMap<String, Long> counts = new HashMap<>();
        for (long i = 0; i < 1000000; i++) counts.merge("w" + (i * 7919) % 5000, 1L, Long::sum);
        System.out.println(counts.size());
        System.out.println(counts.get("w42"));
    }
}
