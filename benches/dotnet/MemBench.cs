using System.Diagnostics;
using Fluid;
using Fluid.Values;

namespace FluidBench;

public class MemBench
{
    private const int ProductCount = 100;
    private const string Lorem = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat. Duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur. Excepteur sint occaecat cupidatat non proident, sunt in culpa qui officia deserunt mollit anim id est laborum";

    private const string ProductTemplate = "<ul id='products'>\n  {% for product in products %}\n    <li>\n      <h2>{{ product.name }}</h2>\n           Only {{ product.price }}\n           {{ product.description | truncate: 15 }}\n    </li>\n  {% endfor %}\n</ul>\n";

    static long GetCurrentRSS()
    {
        try
        {
            var lines = File.ReadAllLines("/proc/self/status");
            foreach (var line in lines)
            {
                if (line.StartsWith("VmRSS:"))
                {
                    var parts = line.Split(new[] { ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries);
                    if (parts.Length >= 2 && long.TryParse(parts[1], out var kb))
                        return kb * 1024;
                }
            }
        }
        catch { }
        return 0;
    }

    static long GetPeakRSS()
    {
        try
        {
            var lines = File.ReadAllLines("/proc/self/status");
            foreach (var line in lines)
            {
                if (line.StartsWith("VmHWM:"))
                {
                    var parts = line.Split(new[] { ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries);
                    if (parts.Length >= 2 && long.TryParse(parts[1], out var kb))
                        return kb * 1024;
                }
            }
        }
        catch { }
        return 0;
    }

    static void Report(string label, long gcBefore, long gcAfter)
    {
        var rss = GetCurrentRSS();
        var rssPeak = GetPeakRSS();
        var gcAllocated = gcAfter - gcBefore;
        Console.WriteLine($"{label}:");
        Console.WriteLine($"  GC allocated:    {gcAllocated} bytes ({gcAllocated / 1024.0:F2} KB)  [heap only]");
        Console.WriteLine($"  Current RSS:     {rss} bytes ({rss / 1024.0:F2} KB)  [total process]");
        Console.WriteLine($"  Peak RSS (HWM):  {rssPeak} bytes ({rssPeak / 1024.0:F2} KB)  [total process]");
        Console.WriteLine();
    }

    public static void Run()
    {
        var products = new List<Product>(ProductCount);
        for (int i = 0; i < ProductCount; i++)
        {
            products.Add(new Product { Name = "Name" + i, Price = i, Description = Lorem });
        }

        var parser = new FluidParser();
        var options = TemplateOptions.Default;

        // Warm up
        parser.TryParse(ProductTemplate, out var template, out _);
        var warmCtx = new TemplateContext(options).SetValue("products", products);
        _ = template.Render(warmCtx);

        // Measure: Parse only x1000
        GC.Collect();
        GC.WaitForPendingFinalizers();
        GC.Collect();
        long gcBefore = GC.GetTotalMemory(false);
        for (int i = 0; i < 1000; i++)
        {
            _ = parser.Parse(ProductTemplate);
        }
        long gcAfter = GC.GetTotalMemory(false);
        Report("Parse x1000", gcBefore, gcAfter);
        Console.WriteLine($"  Per operation: {(gcAfter - gcBefore) / 1000.0:F2} bytes");
        Console.WriteLine();

        // Measure: Render x1000
        parser.TryParse(ProductTemplate, out template, out _);
        GC.Collect();
        GC.WaitForPendingFinalizers();
        GC.Collect();
        gcBefore = GC.GetTotalMemory(false);
        for (int i = 0; i < 1000; i++)
        {
            var context = new TemplateContext(options).SetValue("products", products);
            _ = template.Render(context);
        }
        gcAfter = GC.GetTotalMemory(false);
        Report("Render x1000", gcBefore, gcAfter);
        Console.WriteLine($"  Per operation: {(gcAfter - gcBefore) / 1000.0:F2} bytes");
        Console.WriteLine();

        // Measure: ParseAndRender x1000
        GC.Collect();
        GC.WaitForPendingFinalizers();
        GC.Collect();
        gcBefore = GC.GetTotalMemory(false);
        for (int i = 0; i < 1000; i++)
        {
            parser.TryParse(ProductTemplate, out var t, out _);
            var context = new TemplateContext(options).SetValue("products", products);
            _ = t.Render(context);
        }
        gcAfter = GC.GetTotalMemory(false);
        Report("ParseAndRender x1000", gcBefore, gcAfter);
        Console.WriteLine($"  Per operation: {(gcAfter - gcBefore) / 1000.0:F2} bytes");
        Console.WriteLine();

        // Single render detailed
        GC.Collect();
        GC.WaitForPendingFinalizers();
        GC.Collect();
        parser.TryParse(ProductTemplate, out template, out _);
        gcBefore = GC.GetTotalMemory(false);
        var ctx = new TemplateContext(options).SetValue("products", products);
        _ = template.Render(ctx);
        gcAfter = GC.GetTotalMemory(false);
        Report("Single Render (detailed)", gcBefore, gcAfter);
    }
}
