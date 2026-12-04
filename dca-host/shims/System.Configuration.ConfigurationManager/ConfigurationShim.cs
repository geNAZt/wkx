using System.Collections.Specialized;
using System.ComponentModel;
using System.Globalization;
using System.Reflection;
using System.Text.Json;

namespace System.Configuration
{
    public static class ConfigurationManager
    {
        public static NameValueCollection AppSettings { get; } = [];
        public static ConnectionStringSettingsCollection ConnectionStrings { get; } = [];
        public static object? GetSection(string sectionName) => null;
    }

    public sealed class ConnectionStringSettings
    {
        public ConnectionStringSettings() { }
        public ConnectionStringSettings(string name, string connectionString)
        {
            Name = name;
            ConnectionString = connectionString;
        }
        public string Name { get; set; } = string.Empty;
        public string ConnectionString { get; set; } = string.Empty;
        public string ProviderName { get; set; } = string.Empty;
    }

    public sealed class ConnectionStringSettingsCollection : List<ConnectionStringSettings>
    {
        public ConnectionStringSettings? this[string name] =>
            this.FirstOrDefault(c => string.Equals(c.Name, name, StringComparison.OrdinalIgnoreCase));
    }

    public abstract class SettingsBase
    {
        private readonly Dictionary<string, object?> _values = new(StringComparer.Ordinal);
        private bool _loadedFromDisk;

        public bool IsSynchronized { get; private set; }

        public static SettingsBase Synchronized(SettingsBase settingsBase)
        {
            settingsBase.IsSynchronized = true;
            return settingsBase;
        }

        protected virtual string? ResolveStorageFilePath() => null;

        private void EnsureLoadedFromDisk()
        {
            if (_loadedFromDisk) return;
            _loadedFromDisk = true;

            var path = ResolveStorageFilePath();
            if (string.IsNullOrWhiteSpace(path) || !File.Exists(path)) return;

            try
            {
                var json = File.ReadAllText(path);
                var raw = JsonSerializer.Deserialize<Dictionary<string, string?>>(json);
                if (raw is null) return;

                foreach (var (key, strVal) in raw)
                {
                    if (_values.ContainsKey(key)) continue;
                    var prop = GetType().GetProperty(key, BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic);
                    if (prop is not null)
                    {
                        _values[key] = ConvertStoredString(strVal, prop.PropertyType);
                    }
                    else
                    {
                        _values[key] = strVal;
                    }
                }
            }
            catch
            {
                // Ignore corrupt or unreadable persisted settings file
            }
        }

        private static object? ConvertStoredString(string? raw, Type targetType)
        {
            if (raw is null)
            {
                return targetType.IsValueType ? Activator.CreateInstance(targetType) : null;
            }
            var nonNullType = Nullable.GetUnderlyingType(targetType) ?? targetType;
            if (nonNullType == typeof(string)) return raw;
            try
            {
                var conv = TypeDescriptor.GetConverter(nonNullType);
                if (conv.CanConvertFrom(typeof(string)))
                {
                    return conv.ConvertFromInvariantString(raw);
                }
                return Convert.ChangeType(raw, nonNullType, CultureInfo.InvariantCulture);
            }
            catch
            {
                return targetType.IsValueType ? Activator.CreateInstance(targetType) : null;
            }
        }

        public virtual object? this[string propertyName]
        {
            get
            {
                EnsureLoadedFromDisk();
                if (_values.TryGetValue(propertyName, out var v))
                {
                    return v;
                }

                var resolved = ResolveDefaultPropertyValue(propertyName);
                _values[propertyName] = resolved;
                return resolved;
            }
            set => _values[propertyName] = value;
        }

        private object? ResolveDefaultPropertyValue(string propertyName)
        {
            var prop = GetType().GetProperty(propertyName, BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic);
            if (prop is null) return null;

            var defAttr = prop.GetCustomAttribute<DefaultSettingValueAttribute>();
            if (defAttr is not null)
            {
                return ConvertStoredString(defAttr.Value, prop.PropertyType);
            }

            return prop.PropertyType.IsValueType ? Activator.CreateInstance(prop.PropertyType) : null;
        }

        public virtual void Save()
        {
            var path = ResolveStorageFilePath();
            if (string.IsNullOrWhiteSpace(path)) return;

            try
            {
                EnsureLoadedFromDisk();
                var dir = Path.GetDirectoryName(path);
                if (!string.IsNullOrEmpty(dir))
                {
                    Directory.CreateDirectory(dir);
                }

                var serializable = new Dictionary<string, string?>(_values.Count, StringComparer.Ordinal);
                foreach (var (key, val) in _values)
                {
                    serializable[key] = val switch
                    {
                        null => null,
                        IFormattable fmt => fmt.ToString(null, CultureInfo.InvariantCulture),
                        _ => val.ToString(),
                    };
                }

                File.WriteAllText(path, JsonSerializer.Serialize(serializable));
            }
            catch
            {
                // Ignore transient settings persistence errors
            }
        }

        protected void ClearValues(bool markLoaded)
        {
            _values.Clear();
            _loadedFromDisk = markLoaded;
        }
    }

    public abstract class ApplicationSettingsBase : SettingsBase, INotifyPropertyChanged
    {
        public static string? StorageDirectory { get; set; }

        public event PropertyChangedEventHandler? PropertyChanged;

        protected override string? ResolveStorageFilePath()
        {
            var baseDir = string.IsNullOrWhiteSpace(StorageDirectory)
                ? Path.Combine(Path.GetTempPath(), "wkx-dca-settings")
                : StorageDirectory;
            var rawName = GetType().FullName ?? GetType().Name;
            var safeName = string.Concat(rawName.Select(ch =>
                char.IsLetterOrDigit(ch) || ch is '.' or '_' or '-' ? ch : '_'));
            return Path.Combine(baseDir, $"{safeName}.json");
        }

        public override object? this[string propertyName]
        {
            get => base[propertyName];
            set
            {
                base[propertyName] = value;
                OnPropertyChanged(this, new PropertyChangedEventArgs(propertyName));
            }
        }

        protected void OnPropertyChanged(object sender, PropertyChangedEventArgs e)
            => PropertyChanged?.Invoke(sender, e);

        public virtual void Reset()
        {
            ClearValues(markLoaded: true);
            var path = ResolveStorageFilePath();
            if (!string.IsNullOrWhiteSpace(path) && File.Exists(path))
            {
                try
                {
                    File.Delete(path);
                }
                catch
                {
                    // Ignore delete error
                }
            }
        }

        public virtual void Reload()
        {
            ClearValues(markLoaded: false);
        }

        public virtual void Upgrade() { }
    }

    public enum SettingsSerializeAs
    {
        String = 0,
        Xml = 1,
        Binary = 2,
        ProviderSpecific = 3,
    }

    [AttributeUsage(AttributeTargets.Property)]
    public class SettingAttribute : Attribute;

    [AttributeUsage(AttributeTargets.Property)]
    public sealed class UserScopedSettingAttribute : SettingAttribute;

    [AttributeUsage(AttributeTargets.Property)]
    public sealed class ApplicationScopedSettingAttribute : SettingAttribute;

    [AttributeUsage(AttributeTargets.Property)]
    public sealed class DefaultSettingValueAttribute(string value) : Attribute
    {
        public string Value { get; } = value;
    }

    [AttributeUsage(AttributeTargets.Class | AttributeTargets.Property)]
    public sealed class SettingsProviderAttribute(Type providerType) : Attribute
    {
        public string ProviderTypeName { get; } = providerType.AssemblyQualifiedName ?? providerType.FullName ?? string.Empty;
    }

    [AttributeUsage(AttributeTargets.Class | AttributeTargets.Property)]
    public sealed class SettingsSerializeAsAttribute(SettingsSerializeAs serializeAs) : Attribute
    {
        public SettingsSerializeAs SerializeAs { get; } = serializeAs;
    }
}
