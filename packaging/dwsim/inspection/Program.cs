// Run with a .NET 10+ SDK. Reads ECMA-335 metadata without loading or executing the DLLs.
using System.Reflection.Metadata;
using System.Reflection.PortableExecutable;
using System.Text.Json;

if (args.Length != 1) throw new ArgumentException("Expected one publish directory");
var result = new SortedDictionary<string, string[]>();
foreach (var path in Directory.EnumerateFiles(args[0], "*.dll", SearchOption.AllDirectories))
{
    using var stream = File.OpenRead(path);
    using var pe = new PEReader(stream);
    if (!pe.HasMetadata) continue; // CoolProp on Windows
    var reader = pe.GetMetadataReader();
    var name = reader.GetString(reader.GetAssemblyDefinition().Name);
    if (name.StartsWith("DWSIM.", StringComparison.Ordinal))
    {
        foreach (var handle in reader.ManifestResources)
        {
            var resource = reader.GetString(reader.GetManifestResource(handle).Name);
            if (!resource.EndsWith(".resources", StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException($"Unexpected embedded DWSIM data: {name} / {resource}");
        }
    }
    var references = reader.AssemblyReferences
        .Select(handle => reader.GetString(reader.GetAssemblyReference(handle).Name))
        .OrderBy(reference => reference, StringComparer.Ordinal).ToArray();
    result.Add(Path.GetRelativePath(args[0], path), references.Append(name).ToArray());
}
if (result.Count == 0) throw new InvalidDataException("No managed assemblies");
Console.WriteLine(JsonSerializer.Serialize(result));
