using System.Globalization;
using System.Text.Json;

namespace Microsoft.Win32
{
    public enum RegistryHive
    {
        ClassesRoot = unchecked((int)0x80000000),
        CurrentUser = unchecked((int)0x80000001),
        LocalMachine = unchecked((int)0x80000002),
        Users = unchecked((int)0x80000003),
        PerformanceData = unchecked((int)0x80000004),
        CurrentConfig = unchecked((int)0x80000005),
    }

    public enum RegistryView
    {
        Default = 0,
        Registry64 = 256,
        Registry32 = 512,
    }

    public enum RegistryValueKind
    {
        None = -1,
        Unknown = 0,
        String = 1,
        ExpandString = 2,
        Binary = 3,
        DWord = 4,
        MultiString = 7,
        QWord = 11,
    }

    [Flags]
    public enum RegistryValueOptions
    {
        None = 0,
        DoNotExpandEnvironmentNames = 1,
    }

    internal sealed class PersistedRegistryValue
    {
        public RegistryValueKind Kind { get; set; }
        public string? StringValue { get; set; }
        public string[]? MultiStringValue { get; set; }
        public long? NumericValue { get; set; }
        public string? BinaryBase64 { get; set; }

        public static PersistedRegistryValue FromObject(object value, RegistryValueKind explicitKind)
        {
            var kind = explicitKind == RegistryValueKind.Unknown
                ? InferKind(value)
                : explicitKind;

            return kind switch
            {
                RegistryValueKind.DWord => new PersistedRegistryValue
                {
                    Kind = RegistryValueKind.DWord,
                    NumericValue = Convert.ToInt32(value, CultureInfo.InvariantCulture),
                },
                RegistryValueKind.QWord => new PersistedRegistryValue
                {
                    Kind = RegistryValueKind.QWord,
                    NumericValue = Convert.ToInt64(value, CultureInfo.InvariantCulture),
                },
                RegistryValueKind.Binary => new PersistedRegistryValue
                {
                    Kind = RegistryValueKind.Binary,
                    BinaryBase64 = Convert.ToBase64String(value as byte[] ?? []),
                },
                RegistryValueKind.MultiString => new PersistedRegistryValue
                {
                    Kind = RegistryValueKind.MultiString,
                    MultiStringValue = value as string[] ?? [],
                },
                _ => new PersistedRegistryValue
                {
                    Kind = kind == RegistryValueKind.Unknown ? RegistryValueKind.String : kind,
                    StringValue = value switch
                    {
                        IFormattable fmt => fmt.ToString(null, CultureInfo.InvariantCulture),
                        _ => value.ToString() ?? string.Empty,
                    },
                },
            };
        }

        public object ToObject(RegistryValueOptions options) => Kind switch
        {
            RegistryValueKind.DWord => unchecked((int)(NumericValue ?? 0L)),
            RegistryValueKind.QWord => NumericValue ?? 0L,
            RegistryValueKind.Binary => string.IsNullOrEmpty(BinaryBase64)
                ? Array.Empty<byte>()
                : Convert.FromBase64String(BinaryBase64),
            RegistryValueKind.MultiString => MultiStringValue ?? Array.Empty<string>(),
            RegistryValueKind.ExpandString when !options.HasFlag(RegistryValueOptions.DoNotExpandEnvironmentNames)
                => Environment.ExpandEnvironmentVariables(StringValue ?? string.Empty),
            _ => StringValue ?? string.Empty,
        };

        private static RegistryValueKind InferKind(object value) => value switch
        {
            byte[] => RegistryValueKind.Binary,
            string[] => RegistryValueKind.MultiString,
            int or uint or short or ushort or byte or sbyte => RegistryValueKind.DWord,
            long or ulong => RegistryValueKind.QWord,
            _ => RegistryValueKind.String,
        };
    }

    internal sealed class PersistedRegistryNode
    {
        public Dictionary<string, PersistedRegistryValue> Values { get; set; } = new(StringComparer.OrdinalIgnoreCase);
        public Dictionary<string, PersistedRegistryNode> SubKeys { get; set; } = new(StringComparer.OrdinalIgnoreCase);
    }

    internal sealed class RegistryHiveStore
    {
        private readonly object _gate = new();
        private PersistedRegistryNode? _root;
        private string? _loadedPath;

        public RegistryHiveStore(string rootName, RegistryHive hive)
        {
            RootName = rootName;
            Hive = hive;
        }

        public string RootName { get; }
        public RegistryHive Hive { get; }

        private string ResolveFilePath()
        {
            var baseDir = string.IsNullOrWhiteSpace(Registry.StorageDirectory)
                ? Path.Combine(Path.GetTempPath(), "wkx-dca-registry")
                : Registry.StorageDirectory;
            return Path.Combine(baseDir, $"{RootName}.json");
        }

        private PersistedRegistryNode EnsureLoaded()
        {
            var targetPath = ResolveFilePath();
            if (_root is not null && string.Equals(_loadedPath, targetPath, StringComparison.Ordinal))
            {
                return _root;
            }

            _loadedPath = targetPath;
            _root = new PersistedRegistryNode();

            if (File.Exists(targetPath))
            {
                try
                {
                    var json = File.ReadAllText(targetPath);
                    var loaded = JsonSerializer.Deserialize<PersistedRegistryNode>(json);
                    if (loaded is not null)
                    {
                        NormalizeCaseInsensitive(loaded);
                        _root = loaded;
                    }
                }
                catch
                {
                    // Ignore corrupt registry backing store
                }
            }

            return _root;
        }

        private static void NormalizeCaseInsensitive(PersistedRegistryNode node)
        {
            node.Values = new Dictionary<string, PersistedRegistryValue>(node.Values ?? [], StringComparer.OrdinalIgnoreCase);
            var sub = new Dictionary<string, PersistedRegistryNode>(StringComparer.OrdinalIgnoreCase);
            if (node.SubKeys is not null)
            {
                foreach (var (k, v) in node.SubKeys)
                {
                    if (v is null) continue;
                    NormalizeCaseInsensitive(v);
                    sub[k] = v;
                }
            }
            node.SubKeys = sub;
        }

        internal void Persist()
        {
            lock (_gate)
            {
                var root = EnsureLoaded();
                var path = _loadedPath ?? ResolveFilePath();
                try
                {
                    var dir = Path.GetDirectoryName(path);
                    if (!string.IsNullOrEmpty(dir))
                    {
                        Directory.CreateDirectory(dir);
                    }
                    File.WriteAllText(path, JsonSerializer.Serialize(root));
                }
                catch
                {
                    // Ignore transient registry persistence errors
                }
            }
        }

        internal T WithNode<T>(string[] segments, bool createMissing, Func<PersistedRegistryNode?, T> action, bool persistAfter = false)
        {
            lock (_gate)
            {
                var cur = EnsureLoaded();
                foreach (var seg in segments)
                {
                    if (!cur.SubKeys.TryGetValue(seg, out var next))
                    {
                        if (!createMissing)
                        {
                            return action(null);
                        }
                        next = new PersistedRegistryNode();
                        cur.SubKeys[seg] = next;
                    }
                    cur = next;
                }

                var result = action(cur);
                if (persistAfter || createMissing)
                {
                    Persist();
                }
                return result;
            }
        }
    }

    public sealed class RegistryKey : IDisposable
    {
        private readonly RegistryHiveStore _store;
        private readonly string[] _segments;

        internal RegistryKey(RegistryHiveStore store, string[] segments)
        {
            _store = store;
            _segments = segments;
        }

        public string Name => _segments.Length == 0
            ? _store.RootName
            : $"{_store.RootName}\\{string.Join('\\', _segments)}";

        public RegistryView View => RegistryView.Default;

        public int SubKeyCount => _store.WithNode(_segments, false, n => n?.SubKeys.Count ?? 0);
        public int ValueCount => _store.WithNode(_segments, false, n => n?.Values.Count ?? 0);

        public static RegistryKey OpenBaseKey(RegistryHive hKey, RegistryView view)
        {
            _ = view;
            return hKey switch
            {
                RegistryHive.ClassesRoot => Registry.ClassesRoot,
                RegistryHive.CurrentUser => Registry.CurrentUser,
                RegistryHive.LocalMachine => Registry.LocalMachine,
                RegistryHive.Users => Registry.Users,
                RegistryHive.CurrentConfig => Registry.CurrentConfig,
                _ => Registry.CurrentUser,
            };
        }

        public RegistryKey? OpenSubKey(string name) => OpenSubKey(name, writable: false);

        public RegistryKey? OpenSubKey(string name, bool writable)
        {
            _ = writable;
            var segs = CombineSegments(name);
            var exists = _store.WithNode(segs, false, n => n is not null);
            return exists ? new RegistryKey(_store, segs) : null;
        }

        public RegistryKey CreateSubKey(string subkey) => CreateSubKey(subkey, writable: true);

        public RegistryKey CreateSubKey(string subkey, bool writable)
        {
            _ = writable;
            var segs = CombineSegments(subkey);
            _store.WithNode(segs, true, _ => true, persistAfter: true);
            return new RegistryKey(_store, segs);
        }

        public void DeleteSubKey(string subkey) => DeleteSubKey(subkey, throwOnMissingSubKey: true);

        public void DeleteSubKey(string subkey, bool throwOnMissingSubKey)
        {
            var rel = ParseSegments(subkey);
            if (rel.Length == 0)
            {
                if (throwOnMissingSubKey) throw new ArgumentException("Invalid subkey name.", nameof(subkey));
                return;
            }

            var parentSegs = _segments.Concat(rel[..^1]).ToArray();
            var leaf = rel[^1];
            var found = _store.WithNode(parentSegs, false, parent =>
            {
                if (parent is null || !parent.SubKeys.TryGetValue(leaf, out var child)) return 0;
                if (child.SubKeys.Count > 0) return -1;
                parent.SubKeys.Remove(leaf);
                return 1;
            }, persistAfter: true);

            if (found == -1)
            {
                throw new InvalidOperationException("Registry key has subkeys and recursive removes are not flagged.");
            }
            if (found == 0 && throwOnMissingSubKey)
            {
                throw new ArgumentException($"Subkey '{subkey}' does not exist.", nameof(subkey));
            }
        }

        public void DeleteSubKeyTree(string subkey) => DeleteSubKeyTree(subkey, throwOnMissingSubKey: true);

        public void DeleteSubKeyTree(string subkey, bool throwOnMissingSubKey)
        {
            var rel = ParseSegments(subkey);
            if (rel.Length == 0)
            {
                if (throwOnMissingSubKey) throw new ArgumentException("Invalid subkey name.", nameof(subkey));
                return;
            }

            var parentSegs = _segments.Concat(rel[..^1]).ToArray();
            var leaf = rel[^1];
            var removed = _store.WithNode(parentSegs, false, parent =>
                parent is not null && parent.SubKeys.Remove(leaf), persistAfter: true);

            if (!removed && throwOnMissingSubKey)
            {
                throw new ArgumentException($"Subkey '{subkey}' does not exist.", nameof(subkey));
            }
        }

        public object? GetValue(string? name) => GetValue(name, defaultValue: null, RegistryValueOptions.None);

        public object? GetValue(string? name, object? defaultValue) => GetValue(name, defaultValue, RegistryValueOptions.None);

        public object? GetValue(string? name, object? defaultValue, RegistryValueOptions options)
        {
            var keyName = name ?? string.Empty;
            return _store.WithNode(_segments, false, node =>
            {
                if (node is not null && node.Values.TryGetValue(keyName, out var entry))
                {
                    return entry.ToObject(options);
                }
                return defaultValue;
            });
        }

        public void SetValue(string? name, object value) => SetValue(name, value, RegistryValueKind.Unknown);

        public void SetValue(string? name, object value, RegistryValueKind valueKind)
        {
            if (value is null) throw new ArgumentNullException(nameof(value));
            var keyName = name ?? string.Empty;
            var persisted = PersistedRegistryValue.FromObject(value, valueKind);
            _store.WithNode(_segments, true, node =>
            {
                node!.Values[keyName] = persisted;
                return true;
            }, persistAfter: true);
        }

        public void DeleteValue(string name) => DeleteValue(name, throwOnMissingValue: true);

        public void DeleteValue(string name, bool throwOnMissingValue)
        {
            var keyName = name ?? string.Empty;
            var removed = _store.WithNode(_segments, false, node =>
                node is not null && node.Values.Remove(keyName), persistAfter: true);
            if (!removed && throwOnMissingValue)
            {
                throw new ArgumentException($"Registry value '{name}' does not exist.", nameof(name));
            }
        }

        public RegistryValueKind GetValueKind(string? name)
        {
            var keyName = name ?? string.Empty;
            return _store.WithNode(_segments, false, node =>
            {
                if (node is not null && node.Values.TryGetValue(keyName, out var entry))
                {
                    return entry.Kind;
                }
                throw new IOException($"Registry value '{name}' does not exist.");
            });
        }

        public string[] GetSubKeyNames() => _store.WithNode(_segments, false, node =>
            node is null ? Array.Empty<string>() : node.SubKeys.Keys.ToArray());

        public string[] GetValueNames() => _store.WithNode(_segments, false, node =>
            node is null ? Array.Empty<string>() : node.Values.Keys.ToArray());

        public void Flush() => _store.Persist();
        public void Close() => _store.Persist();
        public void Dispose() => _store.Persist();

        private string[] CombineSegments(string path)
            => _segments.Concat(ParseSegments(path)).ToArray();

        internal static string[] ParseSegments(string? path)
            => string.IsNullOrWhiteSpace(path)
                ? Array.Empty<string>()
                : path.Split(['\\', '/'], StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
    }

    public static class Registry
    {
        public static string? StorageDirectory { get; set; }

        public static readonly RegistryKey CurrentUser = new(new RegistryHiveStore("HKEY_CURRENT_USER", RegistryHive.CurrentUser), []);
        public static readonly RegistryKey LocalMachine = new(new RegistryHiveStore("HKEY_LOCAL_MACHINE", RegistryHive.LocalMachine), []);
        public static readonly RegistryKey ClassesRoot = new(new RegistryHiveStore("HKEY_CLASSES_ROOT", RegistryHive.ClassesRoot), []);
        public static readonly RegistryKey Users = new(new RegistryHiveStore("HKEY_USERS", RegistryHive.Users), []);
        public static readonly RegistryKey CurrentConfig = new(new RegistryHiveStore("HKEY_CURRENT_CONFIG", RegistryHive.CurrentConfig), []);

        public static object? GetValue(string keyName, string? valueName, object? defaultValue)
        {
            var (hive, subPath) = SplitKeyPath(keyName);
            using var sub = string.IsNullOrEmpty(subPath) ? null : hive.OpenSubKey(subPath);
            return (sub ?? hive).GetValue(valueName, defaultValue);
        }

        public static void SetValue(string keyName, string? valueName, object value)
            => SetValue(keyName, valueName, value, RegistryValueKind.Unknown);

        public static void SetValue(string keyName, string? valueName, object value, RegistryValueKind valueKind)
        {
            var (hive, subPath) = SplitKeyPath(keyName);
            using var sub = string.IsNullOrEmpty(subPath) ? hive : hive.CreateSubKey(subPath);
            sub.SetValue(valueName, value, valueKind);
        }

        private static (RegistryKey Hive, string SubPath) SplitKeyPath(string keyName)
        {
            if (string.IsNullOrWhiteSpace(keyName))
            {
                throw new ArgumentException("Registry key name cannot be empty.", nameof(keyName));
            }
            var segs = RegistryKey.ParseSegments(keyName);
            var root = segs[0].ToUpperInvariant() switch
            {
                "HKEY_CURRENT_USER" or "HKCU" => CurrentUser,
                "HKEY_LOCAL_MACHINE" or "HKLM" => LocalMachine,
                "HKEY_CLASSES_ROOT" or "HKCR" => ClassesRoot,
                "HKEY_USERS" or "HKU" => Users,
                "HKEY_CURRENT_CONFIG" or "HKCC" => CurrentConfig,
                _ => throw new ArgumentException($"Unknown registry root '{segs[0]}'.", nameof(keyName)),
            };
            var rest = segs.Length > 1 ? string.Join('\\', segs.Skip(1)) : string.Empty;
            return (root, rest);
        }
    }
}
