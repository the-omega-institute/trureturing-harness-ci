using System.Collections;
using System.Reflection;
using System.Text.Json;

var engine = Assembly.LoadFrom(args[0]);
var root = args[1];
var scanner = engine.GetType("StrataLint.Engine.JudgeSurfaceRevisionScanner", throwOnError: true)!;
var inventory = engine.GetType("StrataLint.Engine.GitIndexRepositoryFiles", throwOnError: true)!;
const BindingFlags flags = BindingFlags.NonPublic | BindingFlags.Static;
var enumerate = inventory.GetMethod("EnumerateTracked", flags)
    ?? throw new MissingMethodException(inventory.FullName, "EnumerateTracked");
var accepts = scanner.GetMethod("IsJudgeSurfacePath", flags)
    ?? throw new MissingMethodException(scanner.FullName, "IsJudgeSurfacePath");
var scan = scanner.GetMethod("Scan", flags)
    ?? throw new MissingMethodException(scanner.FullName, "Scan");

var entries = (IReadOnlyList<(string RelativePath, string Mode)>)enumerate.Invoke(null, [root])!;
foreach (var (path, _) in entries)
{
    if (!(bool)accepts.Invoke(null, [path])!)
        continue;
    var contents = File.ReadAllText(Path.Combine(root, path));
    var findings = (IEnumerable)scan.Invoke(null, [path, contents])!;
    var messages = findings.Cast<string>();
    Console.WriteLine(JsonSerializer.Serialize(new { path, messages }));
}
