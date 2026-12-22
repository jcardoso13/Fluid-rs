using BenchmarkDotNet.Attributes;
using BenchmarkDotNet.Running;
using Fluid;
using Fluid.Values;

namespace FluidBench;

public class Product
{
    public string Name { get; set; } = "";
    public float Price { get; set; }
    public string Description { get; set; } = "";
}

[MemoryDiagnoser]
[ShortRunJob]
public class FluidBenchmarks
{
    private const int ProductCount = 100;
    private const string Lorem = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat. Duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur. Excepteur sint occaecat cupidatat non proident, sunt in culpa qui officia deserunt mollit anim id est laborum";

    private readonly List<Product> _products = new(ProductCount);
    private readonly FluidParser _parser = new();
    private readonly IFluidTemplate _template;
    private readonly TemplateOptions _options;

    private const string ProductTemplate = "<ul id='products'>\n  {% for product in products %}\n    <li>\n      <h2>{{ product.name }}</h2>\n           Only {{ product.price }}\n           {{ product.description | truncate: 15 }}\n    </li>\n  {% endfor %}\n</ul>\n";

    private const string BlogPostTemplate = "<!-- Page Header -->\n{% assign imagePath = Model.ContentItem.Content.BlogPost.Image.Paths.first %}\n{% if imagePath == nil %}\n    <header class=\"masthead\">\n{% else %}\n    <header class=\"masthead\">\n{% endif %}\n    <div class=\"overlay\"></div>\n    <div class=\"container\">\n        <div class=\"row\">\n            <div class=\"col-lg-8 col-md-10 mx-auto\">\n                <div class=\"post-heading\">\n                    <h1>{{ Model.ContentItem.DisplayText }}</h1>\n                    <h2 class=\"subheading\">{{ Model.ContentItem.Content.BlogPost.Subtitle.Text }}</h2>\n                    <span class=\"meta\">\n                        {% assign format = \"MMMM dd, yyyy\" | t %}\n                        {% assign dateTime = \"DateTime\" | shape_new: utc: Model.ContentItem.CreatedUtc, format: format | shape_stringify %}\n                        {{ \"Posted by\" | t }} <a href=\"#\">{{ Model.ContentItem.Author }}</a> {{ \"on [0]\" | t: dateTime | raw }}\n                    </span>\n                </div>\n            </div>\n        </div>\n    </div>\n</header>\n\n<div class=\"collapse navbar-collapse\" id=\"navbarResponsive\">\n    <ul class=\"navbar-nav ml-auto\">\n        {% for item in Model.Items %}\n        {{ item | shape_render }}\n        {% endfor %}\n    </ul>\n</div>";

    public FluidBenchmarks()
    {
        for (int i = 0; i < ProductCount; i++)
        {
            _products.Add(new Product { Name = "Name" + i, Price = i, Description = Lorem });
        }

        _options = TemplateOptions.Default;
        _parser.TryParse(ProductTemplate, out _template, out _);
    }

    [Benchmark]
    public object Parse() => _parser.Parse(ProductTemplate);

    [Benchmark]
    public object ParseBig() => _parser.Parse(BlogPostTemplate);

    [Benchmark]
    public string Render()
    {
        var context = new TemplateContext(_options).SetValue("products", _products);
        return _template.Render(context);
    }

    [Benchmark]
    public string ParseAndRender()
    {
        _parser.TryParse(ProductTemplate, out var template, out _);
        var context = new TemplateContext(_options).SetValue("products", _products);
        return template.Render(context);
    }
}

public class Program
{
    public static void Main(string[] args)
    {
        if (args.Length > 0 && args[0] == "--mem")
        {
            MemBench.Run();
            return;
        }
        BenchmarkRunner.Run<FluidBenchmarks>();
    }
}
