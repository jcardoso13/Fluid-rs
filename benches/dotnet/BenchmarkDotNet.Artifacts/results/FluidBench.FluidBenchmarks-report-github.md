```

BenchmarkDotNet v0.14.0, Omarchy
Unknown processor
.NET SDK 10.0.405
  [Host]   : .NET 10.0.16 (10.0.1626.57010), Arm64 RyuJIT AdvSIMD
  ShortRun : .NET 10.0.16 (10.0.1626.57010), Arm64 RyuJIT AdvSIMD

Job=ShortRun  IterationCount=3  LaunchCount=1  
WarmupCount=3  

```
| Method         | Mean      | Error     | StdDev    | Gen0   | Allocated |
|--------------- |----------:|----------:|----------:|-------:|----------:|
| Parse          |  2.922 μs | 0.5254 μs | 0.0288 μs | 0.3090 |   2.54 KB |
| ParseBig       |  9.027 μs | 4.2934 μs | 0.2353 μs | 0.8850 |   7.35 KB |
| Render         | 22.844 μs | 3.0901 μs | 0.1694 μs | 4.4250 |  36.31 KB |
| ParseAndRender | 26.949 μs | 2.8618 μs | 0.1569 μs | 4.8218 |  39.53 KB |
