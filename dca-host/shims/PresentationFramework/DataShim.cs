using System.Collections;
using System.Collections.Specialized;
using System.ComponentModel;
using System.Globalization;
using System.Reflection;
using System.Windows.Markup;

namespace System.Windows
{
    public sealed class PropertyPath
    {
        public PropertyPath(string path, params object[] pathParameters)
        {
            Path = path;
            PathParameters = pathParameters;
        }
        public string Path { get; }
        public object[] PathParameters { get; }
    }
}

namespace System.Windows.Data
{
    public enum BindingMode { TwoWay = 0, OneWay = 1, OneTime = 2, OneWayToSource = 3, Default = 4 }
    public enum UpdateSourceTrigger { Default = 0, PropertyChanged = 1, LostFocus = 2, Explicit = 3 }
    public enum RelativeSourceMode { PreviousData = 0, TemplatedParent = 1, Self = 2, FindAncestor = 3 }

    [AttributeUsage(AttributeTargets.Class, AllowMultiple = true)]
    public sealed class ValueConversionAttribute(Type sourceType, Type targetType) : Attribute
    {
        public Type SourceType { get; } = sourceType;
        public Type TargetType { get; } = targetType;
        public Type? ParameterType { get; set; }
    }

    public interface IValueConverter
    {
        object? Convert(object? value, Type targetType, object? parameter, CultureInfo culture);
        object? ConvertBack(object? value, Type targetType, object? parameter, CultureInfo culture);
    }

    public interface IMultiValueConverter
    {
        object? Convert(object?[] values, Type targetType, object? parameter, CultureInfo culture);
        object?[] ConvertBack(object? value, Type[] targetTypes, object? parameter, CultureInfo culture);
    }

    public class RelativeSource : MarkupExtension
    {
        public RelativeSource() { }
        public RelativeSource(RelativeSourceMode mode) => Mode = mode;
        public RelativeSource(RelativeSourceMode mode, Type ancestorType, int ancestorLevel)
        {
            Mode = mode;
            AncestorType = ancestorType;
            AncestorLevel = ancestorLevel;
        }
        public RelativeSourceMode Mode { get; set; }
        public Type? AncestorType { get; set; }
        public int AncestorLevel { get; set; } = 1;
        public override object ProvideValue(IServiceProvider serviceProvider) => this;
    }

    public abstract class BindingBase : MarkupExtension
    {
        public object? FallbackValue { get; set; }
        public object? TargetNullValue { get; set; }
        public string? StringFormat { get; set; }
        public override object? ProvideValue(IServiceProvider serviceProvider) => null;
    }

    public class Binding : BindingBase
    {
        public Binding() { }
        public Binding(string path) => Path = new PropertyPath(path);
        public PropertyPath? Path { get; set; }
        public object? Source { get; set; }
        public string? ElementName { get; set; }
        public RelativeSource? RelativeSource { get; set; }
        public BindingMode Mode { get; set; } = BindingMode.Default;
        public UpdateSourceTrigger UpdateSourceTrigger { get; set; } = UpdateSourceTrigger.Default;
        public IValueConverter? Converter { get; set; }
        public object? ConverterParameter { get; set; }
        public bool ValidatesOnDataErrors { get; set; }
        public bool ValidatesOnExceptions { get; set; }
    }

    public class MultiBinding : BindingBase
    {
        public List<BindingBase> Bindings { get; } = [];
        public IMultiValueConverter? Converter { get; set; }
        public object? ConverterParameter { get; set; }
        public BindingMode Mode { get; set; } = BindingMode.Default;
    }

    public sealed class FilterEventArgs(object? item) : EventArgs
    {
        public object? Item { get; } = item;
        public bool Accepted { get; set; } = true;
    }

    public delegate void FilterEventHandler(object sender, FilterEventArgs e);

    public class CollectionView(IEnumerable collection) : ICollectionView, INotifyPropertyChanged
    {
        private readonly IEnumerable _collection = collection ?? Array.Empty<object>();
        private int _currentPosition = -1;

        public CultureInfo Culture { get; set; } = CultureInfo.CurrentCulture;
        public IEnumerable SourceCollection => _collection;
        public Predicate<object>? Filter { get; set; }
        public bool CanFilter => true;
        public SortDescriptionCollection SortDescriptions { get; } = [];
        public bool CanSort => true;
        public bool CanGroup => false;
        public object? CurrentItem => _collection.Cast<object?>().Skip(_currentPosition).FirstOrDefault();
        public int CurrentPosition => _currentPosition;
        public bool IsEmpty => !_collection.Cast<object?>().Any();

        public event EventHandler? CurrentChanged;
        public event NotifyCollectionChangedEventHandler? CollectionChanged;
        public event PropertyChangedEventHandler? PropertyChanged;

        public IEnumerator GetEnumerator()
        {
            foreach (var item in _collection)
            {
                if (Filter is null || (item is not null && Filter(item)))
                {
                    yield return item;
                }
            }
        }

        public void Refresh()
        {
            CollectionChanged?.Invoke(this, new NotifyCollectionChangedEventArgs(NotifyCollectionChangedAction.Reset));
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(Count)));
        }

        public int Count => _collection.Cast<object?>().Count();

        public bool MoveCurrentTo(object? item)
        {
            var idx = 0;
            foreach (var el in _collection)
            {
                if (Equals(el, item))
                {
                    _currentPosition = idx;
                    CurrentChanged?.Invoke(this, EventArgs.Empty);
                    return true;
                }
                idx++;
            }
            return false;
        }

        public bool MoveCurrentToFirst()
        {
            if (IsEmpty) return false;
            _currentPosition = 0;
            CurrentChanged?.Invoke(this, EventArgs.Empty);
            return true;
        }

        public bool MoveCurrentToLast()
        {
            var count = Count;
            if (count == 0) return false;
            _currentPosition = count - 1;
            CurrentChanged?.Invoke(this, EventArgs.Empty);
            return true;
        }

        public bool MoveCurrentToNext()
        {
            var count = Count;
            if (_currentPosition + 1 >= count) return false;
            _currentPosition++;
            CurrentChanged?.Invoke(this, EventArgs.Empty);
            return true;
        }

        public bool MoveCurrentToPrevious()
        {
            if (_currentPosition <= 0) return false;
            _currentPosition--;
            CurrentChanged?.Invoke(this, EventArgs.Empty);
            return true;
        }
    }

    public class CollectionViewSource : DependencyObject
    {
        private CollectionView? _view;
        private object? _source;

        public object? Source
        {
            get => _source;
            set
            {
                if (!ReferenceEquals(_source, value))
                {
                    _source = value;
                    _view = null;
                }
            }
        }

        public event FilterEventHandler? Filter;

        public ICollectionView? View
        {
            get
            {
                if (Source is not IEnumerable seq) return null;
                _view ??= new CollectionView(seq)
                {
                    Filter = item =>
                    {
                        var handler = Filter;
                        if (handler is null) return true;
                        var args = new FilterEventArgs(item);
                        handler(this, args);
                        return args.Accepted;
                    },
                };
                return _view;
            }
        }

        public static ICollectionView? GetDefaultView(object? source)
            => source as ICollectionView ?? (source is IEnumerable seq ? new CollectionView(seq) : null);
    }

    public sealed class BindingExpression
    {
        private readonly WeakReference<DependencyObject> _targetRef;
        private readonly List<(INotifyPropertyChanged Source, PropertyChangedEventHandler Handler)> _propertySubscriptions = [];
        private readonly List<(FrameworkElement Element, DependencyPropertyChangedEventHandler Handler)> _dataContextSubscriptions = [];
        private Action<FrameworkElement, string>? _visualStateHandler;
        private bool _isUpdatingTarget;
        private bool _isUpdatingSource;
        private bool _detached;

        internal BindingExpression(DependencyObject target, DependencyProperty dp, BindingBase binding)
        {
            _targetRef = new WeakReference<DependencyObject>(target);
            TargetProperty = dp;
            ParentBindingBase = binding;
            ParentBinding = binding as Binding;
            AttachTargetNotifications(target);
        }

        public DependencyObject? Target => _targetRef.TryGetTarget(out var target) ? target : null;
        public DependencyProperty TargetProperty { get; }
        public BindingBase ParentBindingBase { get; }
        public Binding? ParentBinding { get; }
        public object? DataItem { get; private set; }

        private void AttachTargetNotifications(DependencyObject target)
        {
            if (target is not FrameworkElement fe) return;

            if (ParentBinding is { Source: null, ElementName: null, RelativeSource: null } ||
                ParentBindingBase is MultiBinding)
            {
                FrameworkElement? cur = fe;
                while (cur is not null)
                {
                    DependencyPropertyChangedEventHandler dcHandler = (_, _) => UpdateTarget();
                    cur.DataContextChanged += dcHandler;
                    _dataContextSubscriptions.Add((cur, dcHandler));
                    cur = cur.Parent as FrameworkElement;
                }
            }

            if (IsSourceUpdateEnabled())
            {
                _visualStateHandler = (changedFe, propName) =>
                {
                    if (_detached || _isUpdatingTarget) return;
                    if (!ReferenceEquals(changedFe, Target)) return;
                    if (string.Equals(propName, TargetProperty.Name, StringComparison.Ordinal))
                    {
                        var trigger = ParentBinding?.UpdateSourceTrigger ?? UpdateSourceTrigger.Default;
                        if (trigger != UpdateSourceTrigger.Explicit)
                        {
                            UpdateSource();
                        }
                    }
                };
                FrameworkElement.VisualStateChanged += _visualStateHandler;
            }
        }

        private bool IsSourceUpdateEnabled()
        {
            var mode = ParentBinding?.Mode ?? (ParentBindingBase as MultiBinding)?.Mode ?? BindingMode.Default;
            if (mode == BindingMode.TwoWay || mode == BindingMode.OneWayToSource) return true;
            if (mode == BindingMode.Default &&
                TargetProperty.DefaultMetadata is FrameworkPropertyMetadata fpm &&
                fpm.Flags.HasFlag(FrameworkPropertyMetadataOptions.BindsTwoWayByDefault))
            {
                return true;
            }
            return false;
        }

        private void ClearPropertySubscriptions()
        {
            foreach (var (src, handler) in _propertySubscriptions)
            {
                src.PropertyChanged -= handler;
            }
            _propertySubscriptions.Clear();
        }

        internal void Detach()
        {
            if (_detached) return;
            _detached = true;
            ClearPropertySubscriptions();
            foreach (var (fe, handler) in _dataContextSubscriptions)
            {
                fe.DataContextChanged -= handler;
            }
            _dataContextSubscriptions.Clear();
            if (_visualStateHandler is not null)
            {
                FrameworkElement.VisualStateChanged -= _visualStateHandler;
                _visualStateHandler = null;
            }
        }

        public void UpdateSource()
        {
            if (_detached || _isUpdatingTarget || _isUpdatingSource) return;
            var target = Target;
            if (target is null || ParentBinding is null || !IsSourceUpdateEnabled()) return;

            var pathStr = ParentBinding.Path?.Path;
            if (string.IsNullOrWhiteSpace(pathStr) || pathStr == ".") return;

            var rootSource = ResolveBindingSource(target, ParentBinding);
            if (rootSource is null) return;

            if (!TryResolveLeafProperty(rootSource, pathStr, out var leafObj, out var leafProp) ||
                leafObj is null || leafProp is null || !leafProp.CanWrite)
            {
                return;
            }

            _isUpdatingSource = true;
            try
            {
                var currentVal = target.GetValue(TargetProperty);
                if (ParentBinding.Converter is not null)
                {
                    currentVal = ParentBinding.Converter.ConvertBack(
                        currentVal,
                        leafProp.PropertyType,
                        ParentBinding.ConverterParameter,
                        CultureInfo.CurrentCulture);
                }

                if (ReferenceEquals(currentVal, DependencyProperty.UnsetValue)) return;

                var converted = ConvertValueForType(currentVal, leafProp.PropertyType);
                leafProp.SetValue(leafObj, converted);
            }
            catch
            {
                // Ignore transient conversion failures during binding push-back
            }
            finally
            {
                _isUpdatingSource = false;
            }
        }

        public void UpdateTarget()
        {
            if (_detached || _isUpdatingTarget || _isUpdatingSource) return;
            var target = Target;
            if (target is null) return;

            ClearPropertySubscriptions();
            var mode = ParentBinding?.Mode ?? (ParentBindingBase as MultiBinding)?.Mode ?? BindingMode.Default;
            if (mode == BindingMode.OneWayToSource) return;

            _isUpdatingTarget = true;
            try
            {
                object? rawValue;
                bool resolved;

                if (ParentBinding is { } singleBinding)
                {
                    resolved = TryEvaluateSingleBinding(target, singleBinding, mode != BindingMode.OneTime, out rawValue);
                }
                else if (ParentBindingBase is MultiBinding multiBinding)
                {
                    resolved = TryEvaluateMultiBinding(target, multiBinding, out rawValue);
                }
                else
                {
                    return;
                }

                if (!resolved || ReferenceEquals(rawValue, DependencyProperty.UnsetValue))
                {
                    if (ParentBindingBase.FallbackValue is not null)
                    {
                        rawValue = ParentBindingBase.FallbackValue;
                    }
                    else
                    {
                        return;
                    }
                }

                if (rawValue is null && ParentBindingBase.TargetNullValue is not null)
                {
                    rawValue = ParentBindingBase.TargetNullValue;
                }

                if (!string.IsNullOrEmpty(ParentBindingBase.StringFormat) &&
                    (TargetProperty.PropertyType == typeof(string) || TargetProperty.PropertyType == typeof(object)))
                {
                    var fmt = ParentBindingBase.StringFormat!;
                    if (!fmt.Contains('{'))
                    {
                        fmt = "{0:" + fmt + "}";
                    }
                    rawValue = string.Format(CultureInfo.CurrentCulture, fmt, rawValue);
                }

                var finalVal = ConvertValueForType(rawValue, TargetProperty.PropertyType);
                target.SetValue(TargetProperty, finalVal);
            }
            catch
            {
                if (ParentBindingBase.FallbackValue is not null)
                {
                    try
                    {
                        target.SetValue(TargetProperty, ConvertValueForType(ParentBindingBase.FallbackValue, TargetProperty.PropertyType));
                    }
                    catch
                    {
                        // Ignore invalid fallback value
                    }
                }
            }
            finally
            {
                _isUpdatingTarget = false;
            }
        }

        private bool TryEvaluateSingleBinding(DependencyObject target, Binding binding, bool subscribe, out object? value)
        {
            value = null;
            var source = ResolveBindingSource(target, binding);
            DataItem = source;
            if (source is null) return false;

            if (!TryEvaluatePropertyPath(source, binding.Path?.Path, subscribe, out value))
            {
                return false;
            }

            if (binding.Converter is not null)
            {
                value = binding.Converter.Convert(
                    value,
                    TargetProperty.PropertyType,
                    binding.ConverterParameter,
                    CultureInfo.CurrentCulture);
            }

            return !ReferenceEquals(value, DependencyProperty.UnsetValue);
        }

        private bool TryEvaluateMultiBinding(DependencyObject target, MultiBinding multiBinding, out object? value)
        {
            value = null;
            if (multiBinding.Converter is null || multiBinding.Bindings.Count == 0) return false;

            var inputs = new object?[multiBinding.Bindings.Count];
            var targetTypes = new Type[multiBinding.Bindings.Count];
            for (var i = 0; i < multiBinding.Bindings.Count; i++)
            {
                targetTypes[i] = typeof(object);
                if (multiBinding.Bindings[i] is Binding child)
                {
                    if (!TryEvaluateSingleBinding(target, child, subscribe: true, out inputs[i]))
                    {
                        inputs[i] = child.FallbackValue ?? DependencyProperty.UnsetValue;
                    }
                }
                else
                {
                    inputs[i] = DependencyProperty.UnsetValue;
                }
            }

            _ = targetTypes;
            value = multiBinding.Converter.Convert(
                inputs,
                TargetProperty.PropertyType,
                multiBinding.ConverterParameter,
                CultureInfo.CurrentCulture);
            return !ReferenceEquals(value, DependencyProperty.UnsetValue);
        }

        private static object? ResolveBindingSource(DependencyObject target, Binding binding)
        {
            if (binding.Source is not null) return binding.Source;

            if (!string.IsNullOrWhiteSpace(binding.ElementName) && target is FrameworkElement feElem)
            {
                var found = FindElementByName(feElem, binding.ElementName);
                if (found is not null) return found;
            }

            if (binding.RelativeSource is { } rel)
            {
                if (rel.Mode == RelativeSourceMode.Self) return target;
                if (rel.Mode == RelativeSourceMode.FindAncestor && target is FrameworkElement feRel)
                {
                    var cur = feRel.Parent as FrameworkElement;
                    var level = 0;
                    while (cur is not null)
                    {
                        if (rel.AncestorType is null || rel.AncestorType.IsInstanceOfType(cur))
                        {
                            level++;
                            if (level >= Math.Max(1, rel.AncestorLevel))
                            {
                                return cur;
                            }
                        }
                        cur = cur.Parent as FrameworkElement;
                    }
                }
            }

            if (target is FrameworkElement fe)
            {
                FrameworkElement? cur = fe;
                while (cur is not null)
                {
                    if (cur.DataContext is not null) return cur.DataContext;
                    cur = cur.Parent as FrameworkElement;
                }
            }

            return null;
        }

        private static object? FindElementByName(FrameworkElement start, string name)
        {
            var root = start;
            while (root.Parent is FrameworkElement parent)
            {
                root = parent;
            }
            if (string.Equals(root.Name, name, StringComparison.Ordinal)) return root;
            foreach (var (_, ctrlName, targetObj) in root.ConnectedControls)
            {
                if (string.Equals(ctrlName, name, StringComparison.Ordinal)) return targetObj;
                if (targetObj is FrameworkElement ctrlFe && string.Equals(ctrlFe.Name, name, StringComparison.Ordinal))
                {
                    return ctrlFe;
                }
            }
            return null;
        }

        private bool TryEvaluatePropertyPath(object root, string? pathStr, bool subscribe, out object? value)
        {
            value = root;
            if (string.IsNullOrWhiteSpace(pathStr) || pathStr == ".")
            {
                if (subscribe && root is INotifyPropertyChanged rootNpc)
                {
                    SubscribePropertyChanged(rootNpc, string.Empty);
                }
                return true;
            }

            var current = root;
            var parts = pathStr.Split('.', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
            foreach (var part in parts)
            {
                if (current is null)
                {
                    value = null;
                    return false;
                }

                var bracketIdx = part.IndexOf('[');
                var propName = bracketIdx >= 0 ? part[..bracketIdx] : part;

                if (subscribe && current is INotifyPropertyChanged npc)
                {
                    SubscribePropertyChanged(npc, propName);
                }

                if (!string.IsNullOrEmpty(propName))
                {
                    var prop = current.GetType().GetProperty(propName, BindingFlags.Instance | BindingFlags.Public);
                    if (prop is null)
                    {
                        value = null;
                        return false;
                    }
                    current = prop.GetValue(current);
                }

                if (bracketIdx >= 0 && current is not null)
                {
                    var endIdx = part.IndexOf(']', bracketIdx);
                    var keyText = (endIdx > bracketIdx ? part[(bracketIdx + 1)..endIdx] : string.Empty).Trim('\'', '"');
                    if (current is IDictionary dict)
                    {
                        current = dict.Contains(keyText) ? dict[keyText] : null;
                    }
                    else if (current is IList list && int.TryParse(keyText, NumberStyles.Integer, CultureInfo.InvariantCulture, out var listIdx))
                    {
                        current = listIdx >= 0 && listIdx < list.Count ? list[listIdx] : null;
                    }
                    else
                    {
                        var itemProp = current.GetType().GetProperty("Item", [typeof(string)]);
                        if (itemProp is not null)
                        {
                            current = itemProp.GetValue(current, [keyText]);
                        }
                    }
                }
            }

            if (subscribe && current is INotifyPropertyChanged tailNpc)
            {
                SubscribePropertyChanged(tailNpc, string.Empty);
            }

            value = current;
            return true;
        }

        private static bool TryResolveLeafProperty(object root, string pathStr, out object? leafObj, out PropertyInfo? leafProp)
        {
            leafObj = root;
            leafProp = null;
            var parts = pathStr.Split('.', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
            if (parts.Length == 0) return false;

            object? current = root;
            for (var i = 0; i < parts.Length - 1; i++)
            {
                if (current is null) return false;
                var prop = current.GetType().GetProperty(parts[i], BindingFlags.Instance | BindingFlags.Public);
                if (prop is null) return false;
                current = prop.GetValue(current);
            }

            if (current is null) return false;
            leafProp = current.GetType().GetProperty(parts[^1], BindingFlags.Instance | BindingFlags.Public);
            leafObj = current;
            return leafProp is not null;
        }

        private void SubscribePropertyChanged(INotifyPropertyChanged npc, string watchedProperty)
        {
            PropertyChangedEventHandler handler = (_, args) =>
            {
                if (_detached || _isUpdatingTarget || _isUpdatingSource) return;
                if (string.IsNullOrEmpty(watchedProperty) ||
                    string.IsNullOrEmpty(args.PropertyName) ||
                    string.Equals(args.PropertyName, watchedProperty, StringComparison.Ordinal))
                {
                    UpdateTarget();
                }
            };
            npc.PropertyChanged += handler;
            _propertySubscriptions.Add((npc, handler));
        }

        private static object? ConvertValueForType(object? value, Type targetType)
        {
            if (value is null)
            {
                return targetType.IsValueType && Nullable.GetUnderlyingType(targetType) is null
                    ? Activator.CreateInstance(targetType)
                    : null;
            }

            if (targetType.IsInstanceOfType(value)) return value;
            var nonNullTarget = Nullable.GetUnderlyingType(targetType) ?? targetType;
            if (nonNullTarget == typeof(string))
            {
                return value is IFormattable fmt ? fmt.ToString(null, CultureInfo.CurrentCulture) : value.ToString();
            }
            if (nonNullTarget.IsEnum)
            {
                if (value is string s) return Enum.Parse(nonNullTarget, s, ignoreCase: true);
                return Enum.ToObject(nonNullTarget, value);
            }

            var conv = TypeDescriptor.GetConverter(nonNullTarget);
            if (conv.CanConvertFrom(value.GetType()))
            {
                return conv.ConvertFrom(value);
            }
            if (value is IConvertible && typeof(IConvertible).IsAssignableFrom(nonNullTarget))
            {
                return Convert.ChangeType(value, nonNullTarget, CultureInfo.CurrentCulture);
            }
            return value;
        }
    }

    public static class BindingOperations
    {
        private static readonly System.Runtime.CompilerServices.ConditionalWeakTable<DependencyObject, Dictionary<DependencyProperty, BindingExpression>> _bindings = new();

        public static BindingExpression SetBinding(DependencyObject target, DependencyProperty dp, BindingBase binding)
        {
            if (target is null) throw new ArgumentNullException(nameof(target));
            if (dp is null) throw new ArgumentNullException(nameof(dp));
            if (binding is null) throw new ArgumentNullException(nameof(binding));

            var map = _bindings.GetOrCreateValue(target);
            if (map.TryGetValue(dp, out var existing))
            {
                existing.Detach();
            }

            var expr = new BindingExpression(target, dp, binding);
            map[dp] = expr;
            expr.UpdateTarget();
            return expr;
        }

        public static BindingExpression? GetBindingExpression(DependencyObject target, DependencyProperty dp)
        {
            if (target is null || dp is null) return null;
            return _bindings.TryGetValue(target, out var map) && map.TryGetValue(dp, out var expr)
                ? expr
                : null;
        }

        public static void ClearBinding(DependencyObject target, DependencyProperty dp)
        {
            if (target is null || dp is null) return;
            if (_bindings.TryGetValue(target, out var map) && map.Remove(dp, out var existing))
            {
                existing.Detach();
            }
        }
    }
}
