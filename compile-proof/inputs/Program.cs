using System.Text;

// Observe the same CLR working directory and text decoding as the proof projects.
// The native caller supplies the optional source path and owns all SDK commands.
try
{
    var root = Environment.CurrentDirectory;
    var text = args.Length == 0 ? "" : File.ReadAllText(Path.Combine(root, args.Single()));
    using var output = Console.OpenStandardOutput();
    output.Write(Encoding.UTF8.GetBytes(root));
    output.WriteByte(0);
    output.Write(Encoding.UTF8.GetBytes(text));
    return 0;
}
catch (Exception error)
{
    Console.Error.WriteLine("INFRASTRUCTURE_FAILURE compile-proof: " + error.Message);
    return 2;
}
