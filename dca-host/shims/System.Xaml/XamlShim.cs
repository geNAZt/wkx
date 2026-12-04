[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.Markup.ContentPropertyAttribute))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.Markup.XmlnsDefinitionAttribute))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.Markup.XmlnsPrefixAttribute))]

namespace System.Windows.Markup
{
    public abstract class MarkupExtension
    {
        public abstract object? ProvideValue(IServiceProvider serviceProvider);
    }

    public interface IComponentConnector
    {
        void InitializeComponent();
        void Connect(int connectionId, object target);
    }

    public interface IStyleConnector
    {
        void Connect(int connectionId, object target);
    }

    public interface IProvideValueTarget
    {
        object? TargetObject { get; }
        object? TargetProperty { get; }
    }

    public interface IUriContext
    {
        Uri? BaseUri { get; set; }
    }

    public interface INameScope
    {
        void RegisterName(string name, object scopedElement);
        void UnregisterName(string name);
        object? FindName(string name);
    }

    public class NameScope : INameScope
    {
        private readonly Dictionary<string, object> _names = new(StringComparer.Ordinal);
        public void RegisterName(string name, object scopedElement) => _names[name] = scopedElement;
        public void UnregisterName(string name) => _names.Remove(name);
        public object? FindName(string name) => _names.TryGetValue(name, out var o) ? o : null;
    }

    public abstract class ValueSerializer
    {
        public virtual bool CanConvertFromString(string value, IValueSerializerContext? context) => false;
        public virtual bool CanConvertToString(object value, IValueSerializerContext? context) => false;
        public virtual object? ConvertFromString(string value, IValueSerializerContext? context) => throw new NotSupportedException();
        public virtual string ConvertToString(object value, IValueSerializerContext? context) => throw new NotSupportedException();
    }

    public interface IValueSerializerContext : IServiceProvider;

    [AttributeUsage(AttributeTargets.Class)]
    public sealed class RuntimeNamePropertyAttribute(string? name) : Attribute
    {
        public string? Name { get; } = name;
    }

    [AttributeUsage(AttributeTargets.Class)]
    public sealed class UsableDuringInitializationAttribute(bool usable) : Attribute
    {
        public bool Usable { get; } = usable;
    }

    [AttributeUsage(AttributeTargets.Property | AttributeTargets.Method)]
    public sealed class AmbientAttribute : Attribute;
}
