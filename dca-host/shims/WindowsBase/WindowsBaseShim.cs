using System.Collections;
using System.Collections.Specialized;
using System.ComponentModel;
using System.Globalization;
using System.Reflection;

namespace System.Windows
{
    public readonly struct Point(double x, double y) : IEquatable<Point>
    {
        public double X { get; } = x;
        public double Y { get; } = y;
        public bool Equals(Point other) => X.Equals(other.X) && Y.Equals(other.Y);
        public override bool Equals(object? obj) => obj is Point p && Equals(p);
        public override int GetHashCode() => HashCode.Combine(X, Y);
        public static bool operator ==(Point left, Point right) => left.Equals(right);
        public static bool operator !=(Point left, Point right) => !left.Equals(right);
    }

    public readonly struct Size(double width, double height) : IEquatable<Size>
    {
        public static Size Empty { get; } = new(double.NegativeInfinity, double.NegativeInfinity);
        public double Width { get; } = width;
        public double Height { get; } = height;
        public bool IsEmpty => Width < 0;
        public bool Equals(Size other) => Width.Equals(other.Width) && Height.Equals(other.Height);
        public override bool Equals(object? obj) => obj is Size s && Equals(s);
        public override int GetHashCode() => HashCode.Combine(Width, Height);
        public static bool operator ==(Size left, Size right) => left.Equals(right);
        public static bool operator !=(Size left, Size right) => !left.Equals(right);
    }

    public readonly struct Rect(double x, double y, double width, double height) : IEquatable<Rect>
    {
        public static Rect Empty { get; } = new(double.PositiveInfinity, double.PositiveInfinity, double.NegativeInfinity, double.NegativeInfinity);
        public double X { get; } = x;
        public double Y { get; } = y;
        public double Width { get; } = width;
        public double Height { get; } = height;
        public bool IsEmpty => Width < 0;
        public double Left => X;
        public double Top => Y;
        public double Right => IsEmpty ? double.NegativeInfinity : X + Width;
        public double Bottom => IsEmpty ? double.NegativeInfinity : Y + Height;
        public Point TopLeft => new(Left, Top);
        public Point TopRight => new(Right, Top);
        public Point BottomLeft => new(Left, Bottom);
        public Point BottomRight => new(Right, Bottom);
        public Point Location => new(X, Y);
        public Size Size => IsEmpty ? Size.Empty : new(Width, Height);
        public bool Equals(Rect other) => X.Equals(other.X) && Y.Equals(other.Y) && Width.Equals(other.Width) && Height.Equals(other.Height);
        public override bool Equals(object? obj) => obj is Rect r && Equals(r);
        public override int GetHashCode() => HashCode.Combine(X, Y, Width, Height);
        public static bool operator ==(Rect left, Rect right) => left.Equals(right);
        public static bool operator !=(Rect left, Rect right) => !left.Equals(right);
    }

    public readonly struct Vector(double x, double y) : IEquatable<Vector>
    {
        public double X { get; } = x;
        public double Y { get; } = y;
        public bool Equals(Vector other) => X.Equals(other.X) && Y.Equals(other.Y);
        public override bool Equals(object? obj) => obj is Vector v && Equals(v);
        public override int GetHashCode() => HashCode.Combine(X, Y);
    }

    public readonly struct Int32Rect(int x, int y, int width, int height)
    {
        public static Int32Rect Empty { get; } = new(0, 0, 0, 0);
        public int X { get; } = x;
        public int Y { get; } = y;
        public int Width { get; } = width;
        public int Height { get; } = height;
    }

    public readonly struct Duration
    {
        public Duration(TimeSpan timeSpan)
        {
            TimeSpan = timeSpan;
            HasTimeSpan = true;
        }
        public static Duration Automatic => default;
        public static Duration Forever => default;
        public TimeSpan TimeSpan { get; }
        public bool HasTimeSpan { get; }
    }

    public delegate void PropertyChangedCallback(DependencyObject d, DependencyPropertyChangedEventArgs e);
    public delegate void DependencyPropertyChangedEventHandler(object sender, DependencyPropertyChangedEventArgs e);
    public delegate object? CoerceValueCallback(DependencyObject d, object? baseValue);
    public delegate bool ValidateValueCallback(object? value);

    public readonly struct DependencyPropertyChangedEventArgs(
        DependencyProperty property,
        object? oldValue,
        object? newValue)
    {
        public DependencyProperty Property { get; } = property;
        public object? OldValue { get; } = oldValue;
        public object? NewValue { get; } = newValue;
    }

    public class PropertyMetadata
    {
        public PropertyMetadata() { }
        public PropertyMetadata(object? defaultValue) => DefaultValue = defaultValue;
        public PropertyMetadata(PropertyChangedCallback propertyChangedCallback) => PropertyChangedCallback = propertyChangedCallback;
        public PropertyMetadata(object? defaultValue, PropertyChangedCallback propertyChangedCallback)
        {
            DefaultValue = defaultValue;
            PropertyChangedCallback = propertyChangedCallback;
        }
        public PropertyMetadata(object? defaultValue, PropertyChangedCallback propertyChangedCallback, CoerceValueCallback coerceValueCallback)
        {
            DefaultValue = defaultValue;
            PropertyChangedCallback = propertyChangedCallback;
            CoerceValueCallback = coerceValueCallback;
        }

        public object? DefaultValue { get; set; }
        public PropertyChangedCallback? PropertyChangedCallback { get; set; }
        public CoerceValueCallback? CoerceValueCallback { get; set; }
    }

    public sealed class DependencyPropertyKey
    {
        internal DependencyPropertyKey(DependencyProperty dp) => DependencyProperty = dp;
        public DependencyProperty DependencyProperty { get; }
    }

    public sealed class DependencyProperty
    {
        public static readonly object UnsetValue = new();

        private DependencyProperty(string name, Type propertyType, Type ownerType, PropertyMetadata? metadata, bool readOnly)
        {
            Name = name;
            PropertyType = propertyType;
            OwnerType = ownerType;
            DefaultMetadata = metadata ?? new PropertyMetadata();
            ReadOnly = readOnly;
        }

        public string Name { get; }
        public Type PropertyType { get; }
        public Type OwnerType { get; }
        public PropertyMetadata DefaultMetadata { get; }
        public bool ReadOnly { get; }

        public static DependencyProperty Register(string name, Type propertyType, Type ownerType, PropertyMetadata? typeMetadata = null, ValidateValueCallback? validateValueCallback = null)
            => new(name, propertyType, ownerType, typeMetadata, readOnly: false);

        public static DependencyPropertyKey RegisterReadOnly(string name, Type propertyType, Type ownerType, PropertyMetadata? typeMetadata = null, ValidateValueCallback? validateValueCallback = null)
            => new(new DependencyProperty(name, propertyType, ownerType, typeMetadata, readOnly: true));

        public static DependencyProperty RegisterAttached(string name, Type propertyType, Type ownerType, PropertyMetadata? defaultMetadata = null, ValidateValueCallback? validateValueCallback = null)
            => new(name, propertyType, ownerType, defaultMetadata, readOnly: false);

        public static DependencyPropertyKey RegisterAttachedReadOnly(string name, Type propertyType, Type ownerType, PropertyMetadata? defaultMetadata = null, ValidateValueCallback? validateValueCallback = null)
            => new(new DependencyProperty(name, propertyType, ownerType, defaultMetadata, readOnly: true));

        public DependencyProperty AddOwner(Type ownerType, PropertyMetadata? typeMetadata = null) => this;
        public void OverrideMetadata(Type forType, PropertyMetadata typeMetadata) { }
    }

    public class DependencyObject : Threading.DispatcherObject
    {
        private readonly Dictionary<DependencyProperty, object?> _values = [];

        public object? GetValue(DependencyProperty dp)
        {
            if (_values.TryGetValue(dp, out var val)) return val;
            return dp.DefaultMetadata.DefaultValue;
        }

        public void SetValue(DependencyProperty dp, object? value)
        {
            var oldVal = GetValue(dp);
            if (dp.DefaultMetadata.CoerceValueCallback is not null)
            {
                value = dp.DefaultMetadata.CoerceValueCallback(this, value);
            }
            _values[dp] = value;
            if (!Equals(oldVal, value))
            {
                dp.DefaultMetadata.PropertyChangedCallback?.Invoke(
                    this,
                    new DependencyPropertyChangedEventArgs(dp, oldVal, value));
                OnPropertyChanged(new DependencyPropertyChangedEventArgs(dp, oldVal, value));
            }
        }

        public void SetValue(DependencyPropertyKey key, object? value) => SetValue(key.DependencyProperty, value);
        public void ClearValue(DependencyProperty dp) => _values.Remove(dp);
        public object? ReadLocalValue(DependencyProperty dp) =>
            _values.TryGetValue(dp, out var v) ? v : DependencyProperty.UnsetValue;

        protected virtual void OnPropertyChanged(DependencyPropertyChangedEventArgs e) { }
    }

    public abstract class Freezable : DependencyObject
    {
        public bool IsFrozen { get; private set; }
        public bool CanFreeze => true;
        public void Freeze() => IsFrozen = true;
        public Freezable Clone() => CreateInstanceCore();
        protected virtual Freezable CreateInstanceCore() => (Freezable)(Activator.CreateInstance(GetType()) ?? throw new InvalidOperationException());
    }
}

namespace System.Windows.Threading
{
    public enum DispatcherPriority
    {
        Invalid = -1,
        Inactive = 0,
        SystemIdle = 1,
        ApplicationIdle = 2,
        ContextIdle = 3,
        Background = 4,
        Input = 5,
        Loaded = 6,
        Render = 7,
        DataBind = 8,
        Normal = 9,
        Send = 10,
    }

    public abstract class DispatcherObject
    {
        public Dispatcher Dispatcher => Dispatcher.CurrentDispatcher;
        public bool CheckAccess() => true;
        public void VerifyAccess() { }
    }

    public sealed class DispatcherOperation
    {
        public DispatcherPriority Priority => DispatcherPriority.Normal;
    }

    public sealed class Dispatcher
    {
        public static Dispatcher CurrentDispatcher { get; } = new();
        public Thread Thread => Thread.CurrentThread;
        public bool CheckAccess() => true;
        public void VerifyAccess() { }
        public void Invoke(Action callback) => callback();
        public void Invoke(Action callback, DispatcherPriority priority) => callback();
        public T Invoke<T>(Func<T> callback) => callback();
        public Task InvokeAsync(Action callback, DispatcherPriority priority = DispatcherPriority.Normal)
        {
            callback();
            return Task.CompletedTask;
        }
        public DispatcherOperation BeginInvoke(Delegate method, params object?[] args)
        {
            method.DynamicInvoke(args);
            return new DispatcherOperation();
        }
        public DispatcherOperation BeginInvoke(DispatcherPriority priority, Delegate method, params object?[] args)
        {
            method.DynamicInvoke(args);
            return new DispatcherOperation();
        }
    }

    public sealed class DispatcherSynchronizationContext : System.Threading.SynchronizationContext
    {
        public DispatcherSynchronizationContext() : this(Dispatcher.CurrentDispatcher) { }
        public DispatcherSynchronizationContext(Dispatcher dispatcher)
            => Dispatcher = dispatcher ?? throw new ArgumentNullException(nameof(dispatcher));

        public Dispatcher Dispatcher { get; }

        public override void Send(System.Threading.SendOrPostCallback d, object? state)
            => Dispatcher.Invoke(() => d(state));

        public override void Post(System.Threading.SendOrPostCallback d, object? state)
        {
            if (Current is { } current && current != this)
            {
                current.Post(d, state);
                return;
            }
            Dispatcher.BeginInvoke(d, state);
        }

        public override System.Threading.SynchronizationContext CreateCopy()
            => new DispatcherSynchronizationContext(Dispatcher);
    }

    public sealed class DispatcherTimer
    {
        private System.Threading.Timer? _timer;
        private readonly object _gate = new();

        public TimeSpan Interval { get; set; }
        public bool IsEnabled { get; private set; }
        public object? Tag { get; set; }
        public event EventHandler? Tick;

        public void Start()
        {
            lock (_gate)
            {
                if (IsEnabled) return;
                IsEnabled = true;
                var ms = Math.Max(50, (int)Interval.TotalMilliseconds);
                _timer?.Dispose();
                _timer = new System.Threading.Timer(_ =>
                {
                    if (!IsEnabled) return;
                    try
                    {
                        Tick?.Invoke(this, EventArgs.Empty);
                    }
                    catch
                    {
                        // Guard timer callback so unhandled exceptions do not tear down the host.
                    }
                }, null, ms, ms);
            }
        }

        public void Stop()
        {
            lock (_gate)
            {
                IsEnabled = false;
                _timer?.Dispose();
                _timer = null;
            }
        }

        internal void FireOnce() => Tick?.Invoke(this, EventArgs.Empty);
    }
}

namespace System.Windows.Markup
{
    public abstract class InternalTypeHelper
    {
        protected InternalTypeHelper() { }
        protected internal abstract object CreateInstance(Type type, CultureInfo culture);
        protected internal abstract object? GetPropertyValue(PropertyInfo propertyInfo, object target, CultureInfo culture);
        protected internal abstract void SetPropertyValue(PropertyInfo propertyInfo, object target, object? value, CultureInfo culture);
        protected internal abstract Delegate CreateDelegate(Type delegateType, object target, string handler);
        protected internal abstract void AddEventHandler(EventInfo eventInfo, object target, Delegate handler);
    }

    [AttributeUsage(AttributeTargets.Class, Inherited = true)]
    public sealed class ContentPropertyAttribute : Attribute
    {
        public ContentPropertyAttribute() { }
        public ContentPropertyAttribute(string name) => Name = name;
        public string? Name { get; }
    }

    [AttributeUsage(AttributeTargets.Assembly, AllowMultiple = true)]
    public sealed class XmlnsDefinitionAttribute(string xmlNamespace, string clrNamespace) : Attribute
    {
        public string XmlNamespace { get; } = xmlNamespace;
        public string ClrNamespace { get; } = clrNamespace;
        public string? AssemblyName { get; set; }
    }

    [AttributeUsage(AttributeTargets.Assembly, AllowMultiple = true)]
    public sealed class XmlnsPrefixAttribute(string xmlNamespace, string prefix) : Attribute
    {
        public string XmlNamespace { get; } = xmlNamespace;
        public string Prefix { get; } = prefix;
    }
}

namespace System.Windows.Input
{
    public enum FocusNavigationDirection
    {
        Next = 0,
        Previous = 1,
        First = 2,
        Last = 3,
        Left = 4,
        Right = 5,
        Up = 6,
        Down = 7,
    }

    [Flags]
    public enum ModifierKeys
    {
        None = 0,
        Alt = 1,
        Control = 2,
        Shift = 4,
        Windows = 8,
    }

    public enum Key
    {
        None = 0, Cancel = 1, Back = 2, Tab = 3, LineFeed = 4, Clear = 5, Enter = 6, Return = 6,
        Pause = 7, CapsLock = 8, Capital = 8, HangulMode = 9, KanaMode = 9, JunjaMode = 10,
        FinalMode = 11, HanjaMode = 12, KanjiMode = 12, Escape = 13, ImeConvert = 14, ImeNonConvert = 15,
        ImeAccept = 16, ImeModeChange = 17, Space = 18, PageUp = 19, Prior = 19, Next = 20,
        PageDown = 20, End = 21, Home = 22, Left = 23, Up = 24, Right = 25, Down = 26,
        Select = 27, Print = 28, Execute = 29, Snapshot = 30, PrintScreen = 30, Insert = 31, Delete = 32,
        Help = 33, D0 = 34, D1 = 35, D2 = 36, D3 = 37, D4 = 38, D5 = 39, D6 = 40, D7 = 41, D8 = 42, D9 = 43,
        A = 44, B = 45, C = 46, D = 47, E = 48, F = 49, G = 50, H = 51, I = 52, J = 53,
        K = 54, L = 55, M = 56, N = 57, O = 58, P = 59, Q = 60, R = 61, S = 62, T = 63,
        U = 64, V = 65, W = 66, X = 67, Y = 68, Z = 69,
        LWin = 70, RWin = 71, Apps = 72, Sleep = 73,
        NumPad0 = 74, NumPad1 = 75, NumPad2 = 76, NumPad3 = 77, NumPad4 = 78,
        NumPad5 = 79, NumPad6 = 80, NumPad7 = 81, NumPad8 = 82, NumPad9 = 83,
        Multiply = 84, Add = 85, Separator = 86, Subtract = 87, Decimal = 88, Divide = 89,
        F1 = 90, F2 = 91, F3 = 92, F4 = 93, F5 = 94, F6 = 95, F7 = 96, F8 = 97, F9 = 98, F10 = 99, F11 = 100, F12 = 101,
        NumLock = 114, Scroll = 115,
        LeftShift = 116, RightShift = 117, LeftCtrl = 118, RightCtrl = 119, LeftAlt = 120, RightAlt = 121,
    }
}

namespace System.ComponentModel
{
    public readonly struct SortDescription(string propertyName, ListSortDirection direction)
    {
        public string PropertyName { get; } = propertyName;
        public ListSortDirection Direction { get; } = direction;
    }

    public class SortDescriptionCollection : List<SortDescription>;

    public sealed class PropertyFilterAttribute(PropertyFilterOptions filter) : Attribute
    {
        public PropertyFilterOptions Filter { get; } = filter;
    }

    [Flags]
    public enum PropertyFilterOptions { None = 0, Invalid = 1, SetValues = 2, UnsetValues = 4, Valid = 8, All = 15 }

    public interface ICollectionView : IEnumerable, INotifyCollectionChanged
    {
        CultureInfo Culture { get; set; }
        IEnumerable SourceCollection { get; }
        Predicate<object>? Filter { get; set; }
        bool CanFilter { get; }
        SortDescriptionCollection SortDescriptions { get; }
        bool CanSort { get; }
        bool CanGroup { get; }
        object? CurrentItem { get; }
        int CurrentPosition { get; }
        bool IsEmpty { get; }
        void Refresh();
        bool MoveCurrentTo(object? item);
        bool MoveCurrentToFirst();
        bool MoveCurrentToLast();
        bool MoveCurrentToNext();
        bool MoveCurrentToPrevious();
        event EventHandler? CurrentChanged;
    }
}
