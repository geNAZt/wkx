using System.Collections;
using System.Windows.Media;

[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.Markup.IComponentConnector))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.Markup.IStyleConnector))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.DependencyPropertyChangedEventHandler))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.Thickness))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.HorizontalAlignment))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.VerticalAlignment))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.CornerRadius))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.TextWrapping))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.TextAlignment))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.FlowDirection))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.FontWeight))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.FontWeights))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.FontStyle))]
[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof(System.Windows.FontStyles))]

namespace System.Windows
{
    public class RoutedPropertyChangedEventArgs<T>(T oldValue, T newValue) : RoutedEventArgs
    {
        public T OldValue { get; } = oldValue;
        public T NewValue { get; } = newValue;
    }

    public delegate void RoutedPropertyChangedEventHandler<T>(object sender, RoutedPropertyChangedEventArgs<T> e);

    public class SizeChangedEventArgs(Size previousSize, Size newSize) : RoutedEventArgs
    {
        public Size PreviousSize { get; } = previousSize;
        public Size NewSize { get; } = newSize;
        public bool WidthChanged => PreviousSize.Width != NewSize.Width;
        public bool HeightChanged => PreviousSize.Height != NewSize.Height;
    }

    public delegate void SizeChangedEventHandler(object sender, SizeChangedEventArgs e);
    [Flags]
    public enum FrameworkPropertyMetadataOptions
    {
        None = 0,
        AffectsMeasure = 1,
        AffectsArrange = 2,
        AffectsParentMeasure = 4,
        AffectsParentArrange = 8,
        AffectsRender = 16,
        Inherits = 32,
        OverridesInheritanceBehavior = 64,
        NotDataBindable = 128,
        BindsTwoWayByDefault = 256,
        Journal = 1024,
        SubPropertiesDoNotAffectRender = 2048,
    }

    public class FrameworkPropertyMetadata : PropertyMetadata
    {
        public FrameworkPropertyMetadata() { }
        public FrameworkPropertyMetadata(object? defaultValue) : base(defaultValue) { }
        public FrameworkPropertyMetadata(PropertyChangedCallback propertyChangedCallback) : base(propertyChangedCallback) { }
        public FrameworkPropertyMetadata(object? defaultValue, PropertyChangedCallback propertyChangedCallback)
            : base(defaultValue, propertyChangedCallback) { }
        public FrameworkPropertyMetadata(object? defaultValue, FrameworkPropertyMetadataOptions flags) : base(defaultValue)
            => Flags = flags;
        public FrameworkPropertyMetadata(
            object? defaultValue,
            FrameworkPropertyMetadataOptions flags,
            PropertyChangedCallback propertyChangedCallback)
            : base(defaultValue, propertyChangedCallback)
            => Flags = flags;

        public FrameworkPropertyMetadataOptions Flags { get; set; }
    }

    public enum GridUnitType { Auto = 0, Pixel = 1, Star = 2 }

    public readonly struct GridLength(double value, GridUnitType unitType)
    {
        public GridLength(double pixels) : this(pixels, GridUnitType.Pixel) { }
        public static GridLength Auto => new(1.0, GridUnitType.Auto);
        public double Value { get; } = value;
        public GridUnitType GridUnitType { get; } = unitType;
    }

    public enum MessageBoxButton { OK = 0, OKCancel = 1, YesNoCancel = 3, YesNo = 4 }
    public enum MessageBoxImage { None = 0, Hand = 16, Error = 16, Question = 32, Exclamation = 48, Warning = 48, Asterisk = 64, Information = 64 }
    public enum MessageBoxResult { None = 0, OK = 1, Cancel = 2, Yes = 6, No = 7 }

    public static class MessageBox
    {
        public static Func<string, string, MessageBoxButton, MessageBoxImage, MessageBoxResult>? Handler { get; set; }

        public static MessageBoxResult Show(string messageBoxText)
            => Show(messageBoxText, string.Empty, MessageBoxButton.OK, MessageBoxImage.None);

        public static MessageBoxResult Show(string messageBoxText, string caption)
            => Show(messageBoxText, caption, MessageBoxButton.OK, MessageBoxImage.None);

        public static MessageBoxResult Show(string messageBoxText, string caption, MessageBoxButton button)
            => Show(messageBoxText, caption, button, MessageBoxImage.None);

        public static MessageBoxResult Show(string messageBoxText, string caption, MessageBoxButton button, MessageBoxImage icon)
        {
            if (Handler is not null)
            {
                return Handler(messageBoxText, caption, button, icon);
            }
            return button == MessageBoxButton.YesNo || button == MessageBoxButton.YesNoCancel
                ? MessageBoxResult.Yes
                : MessageBoxResult.OK;
        }

        public static MessageBoxResult Show(Window? owner, string messageBoxText)
            => Show(messageBoxText, string.Empty, MessageBoxButton.OK, MessageBoxImage.None);

        public static MessageBoxResult Show(Window? owner, string messageBoxText, string caption)
            => Show(messageBoxText, caption, MessageBoxButton.OK, MessageBoxImage.None);

        public static MessageBoxResult Show(Window? owner, string messageBoxText, string caption, MessageBoxButton button)
            => Show(messageBoxText, caption, button, MessageBoxImage.None);

        public static MessageBoxResult Show(Window? owner, string messageBoxText, string caption, MessageBoxButton button, MessageBoxImage icon)
            => Show(messageBoxText, caption, button, icon);
    }

    public enum WindowStartupLocation { Manual = 0, CenterScreen = 1, CenterOwner = 2 }
    public enum ResizeMode { NoResize = 0, CanMinimize = 1, CanResize = 2, CanResizeWithGrip = 3 }
    public enum SizeToContent { Manual = 0, Width = 1, Height = 2, WidthAndHeight = 3 }
    public enum WindowState { Normal = 0, Minimized = 1, Maximized = 2 }

    public class FrameworkElement : UIElement
    {
        public static readonly DependencyProperty DataContextProperty =
            DependencyProperty.Register(nameof(DataContext), typeof(object), typeof(FrameworkElement));
        public static readonly DependencyProperty NameProperty =
            DependencyProperty.Register(nameof(Name), typeof(string), typeof(FrameworkElement), new PropertyMetadata(string.Empty));
        public static readonly DependencyProperty TagProperty =
            DependencyProperty.Register(nameof(Tag), typeof(object), typeof(FrameworkElement));
        public static readonly DependencyProperty WidthProperty =
            DependencyProperty.Register(nameof(Width), typeof(double), typeof(FrameworkElement), new PropertyMetadata(double.NaN));
        public static readonly DependencyProperty HeightProperty =
            DependencyProperty.Register(nameof(Height), typeof(double), typeof(FrameworkElement), new PropertyMetadata(double.NaN));

        public object? DataContext
        {
            get => GetValue(DataContextProperty);
            set => SetValue(DataContextProperty, value);
        }

        public string Name
        {
            get => (string)(GetValue(NameProperty) ?? string.Empty);
            set => SetValue(NameProperty, value);
        }

        public object? Tag
        {
            get => GetValue(TagProperty);
            set => SetValue(TagProperty, value);
        }

        public double Width { get => (double)(GetValue(WidthProperty) ?? double.NaN); set => SetValue(WidthProperty, value); }
        public double Height { get => (double)(GetValue(HeightProperty) ?? double.NaN); set => SetValue(HeightProperty, value); }
        public double ActualWidth => double.IsNaN(Width) ? 800.0 : Width;
        public double ActualHeight => double.IsNaN(Height) ? 600.0 : Height;
        public double MinWidth { get; set; }
        public double MaxWidth { get; set; } = double.PositiveInfinity;
        public double MinHeight { get; set; }
        public double MaxHeight { get; set; } = double.PositiveInfinity;
        public Thickness Margin { get; set; }
        public HorizontalAlignment HorizontalAlignment { get; set; } = HorizontalAlignment.Stretch;
        public VerticalAlignment VerticalAlignment { get; set; } = VerticalAlignment.Stretch;
        public object? ToolTip { get; set; }
        public Controls.ContextMenu? ContextMenu { get; set; }
        public ResourceDictionary Resources { get; set; } = [];
        public Style? Style { get; set; }
        public DependencyObject? Parent { get; internal set; }
        public Wkx.UiShim.UiControl? HydratedBamlControl { get; internal set; }
        public List<(int ConnectionId, string? Name, object Target)> ConnectedControls { get; } = [];

        public event RoutedEventHandler? Loaded;
        public event RoutedEventHandler? Unloaded;
        public event SizeChangedEventHandler? SizeChanged;
        public event DependencyPropertyChangedEventHandler? DataContextChanged;
        public static event Action<FrameworkElement, string>? VisualStateChanged;
#pragma warning disable CS0067
        public event Controls.ContextMenuEventHandler? ContextMenuOpening;
        public event Controls.ContextMenuEventHandler? ContextMenuClosing;
#pragma warning restore CS0067

        public void RaiseLoaded() => Loaded?.Invoke(this, new RoutedEventArgs());
        public void RaiseUnloaded() => Unloaded?.Invoke(this, new RoutedEventArgs());
        public void RaiseSizeChanged(Size prev, Size next) => SizeChanged?.Invoke(this, new SizeChangedEventArgs(prev, next));

        public object? TryFindResource(object resourceKey)
        {
            if (resourceKey is null) return null;
            var visited = new HashSet<ResourceDictionary>();
            DependencyObject? cur = this;
            while (cur is not null)
            {
                if (cur is FrameworkElement fe && TryFindInDictionary(fe.Resources, resourceKey, visited, out var val))
                {
                    return val;
                }
                cur = (cur as FrameworkElement)?.Parent as DependencyObject;
            }
            if (Application.Current is { } app && TryFindInDictionary(app.Resources, resourceKey, visited, out var appVal))
            {
                return appVal;
            }
            return null;
        }

        private static bool TryFindInDictionary(
            ResourceDictionary dict,
            object key,
            HashSet<ResourceDictionary> visited,
            out object? value)
        {
            if (!visited.Add(dict))
            {
                value = null;
                return false;
            }

            if (dict.TryGetValue(key, out value))
            {
                return true;
            }

            for (var i = dict.MergedDictionaries.Count - 1; i >= 0; i--)
            {
                var merged = dict.MergedDictionaries[i];
                if (merged is not null && TryFindInDictionary(merged, key, visited, out value))
                {
                    return true;
                }
            }

            value = null;
            return false;
        }

        public Data.BindingExpression SetBinding(DependencyProperty dp, Data.BindingBase binding)
            => Data.BindingOperations.SetBinding(this, dp, binding);

        public Data.BindingExpression SetBinding(DependencyProperty dp, string path)
            => Data.BindingOperations.SetBinding(this, dp, new Data.Binding(path));

        public object FindResource(object resourceKey)
            => TryFindResource(resourceKey)
               ?? throw new KeyNotFoundException($"Resource '{resourceKey}' not found.");

        protected override void OnPropertyChanged(DependencyPropertyChangedEventArgs e)
        {
            base.OnPropertyChanged(e);
            if (e.Property == DataContextProperty)
            {
                DataContextChanged?.Invoke(this, e);
            }
            VisualStateChanged?.Invoke(this, e.Property.Name);
        }
    }

    public class ResourceDictionary : Dictionary<object, object?>
    {
        public Uri? Source { get; set; }
        public List<ResourceDictionary> MergedDictionaries { get; } = [];
    }

    public class SetterBase
    {
        public bool IsSealed { get; }
    }

    public class Setter : SetterBase
    {
        public Setter() { }
        public Setter(DependencyProperty property, object? value)
        {
            Property = property;
            Value = value;
        }
        public DependencyProperty? Property { get; set; }
        public object? Value { get; set; }
        public string? TargetName { get; set; }
    }

    public abstract class TriggerBase;

    public class Trigger : TriggerBase
    {
        public DependencyProperty? Property { get; set; }
        public object? Value { get; set; }
        public List<SetterBase> Setters { get; } = [];
    }

    public class DataTrigger : TriggerBase
    {
        public Data.BindingBase? Binding { get; set; }
        public object? Value { get; set; }
        public List<SetterBase> Setters { get; } = [];
    }

    public class MultiDataTrigger : TriggerBase
    {
        public List<Condition> Conditions { get; } = [];
        public List<SetterBase> Setters { get; } = [];
    }

    public class Condition
    {
        public Data.BindingBase? Binding { get; set; }
        public DependencyProperty? Property { get; set; }
        public object? Value { get; set; }
    }

    public class Style
    {
        public Style() { }
        public Style(Type targetType) => TargetType = targetType;
        public Type? TargetType { get; set; }
        public Style? BasedOn { get; set; }
        public List<SetterBase> Setters { get; } = [];
        public List<TriggerBase> Triggers { get; } = [];
    }

    public class FrameworkTemplate
    {
        public ResourceDictionary Resources { get; set; } = [];
    }

    public class DataTemplate : FrameworkTemplate
    {
        public object? DataType { get; set; }
        public List<TriggerBase> Triggers { get; } = [];
    }

    public class ControlTemplate : FrameworkTemplate
    {
        public Type? TargetType { get; set; }
        public List<TriggerBase> Triggers { get; } = [];
    }

    public class Application
    {
        public static Application? Current { get; } = new();
        public ResourceDictionary Resources { get; set; } = [];
        public Window? MainWindow { get; set; } = new();
        public static List<Uri> LoadedComponentUris { get; } = [];
        public static List<string> ConnectionLog { get; } = [];

        public static void LoadComponent(object component, Uri resourceLocator)
        {
            LoadedComponentUris.Add(resourceLocator);
            var hydrated = Markup.BamlHydrator.HydrateAndConnect(component, resourceLocator, ConnectionLog);
            if (component is FrameworkElement fe)
            {
                if (string.IsNullOrEmpty(fe.Name))
                {
                    fe.Name = Path.GetFileNameWithoutExtension(resourceLocator.OriginalString);
                }
                fe.HydratedBamlControl = hydrated;
            }
        }
    }

    public class Window : Controls.ContentControl
    {
        private bool _isClosed;

        public static Func<Window, bool?>? ShowDialogHandler { get; set; }
        public static Action<Window>? ShowHandler { get; set; }

        public string Title { get; set; } = string.Empty;
        public Window? Owner { get; set; }
        public WindowStartupLocation WindowStartupLocation { get; set; }
        public ResizeMode ResizeMode { get; set; } = ResizeMode.CanResize;
        public SizeToContent SizeToContent { get; set; }
        public WindowState WindowState { get; set; }
        public bool? DialogResult { get; set; }
        public bool ShowInTaskbar { get; set; } = true;
        public bool IsClosed => _isClosed;

        public event EventHandler? Closed;
        public static Window? GetWindow(DependencyObject? dependencyObject)
        {
            var cur = dependencyObject;
            while (cur is not null)
            {
                if (cur is Window w) return w;
                cur = (cur as FrameworkElement)?.Parent as DependencyObject;
            }
            return Application.Current?.MainWindow;
        }
        public void Show()
        {
            _isClosed = false;
            RaiseLoaded();
            ShowHandler?.Invoke(this);
        }
        public bool? ShowDialog()
        {
            _isClosed = false;
            if (ShowDialogHandler is { } handler)
            {
                return handler(this);
            }
            RaiseLoaded();
            return DialogResult ?? true;
        }
        public void Close()
        {
            if (_isClosed) return;
            _isClosed = true;
            Closed?.Invoke(this, EventArgs.Empty);
        }
    }
}

namespace Microsoft.Win32
{
    public abstract class CommonDialog
    {
        public static Func<CommonDialog, bool?>? ShowDialogHandler { get; set; }

        public virtual bool? ShowDialog()
        {
            if (ShowDialogHandler is { } handler)
            {
                return handler(this);
            }
            return false;
        }
    }

    public abstract class FileDialog : CommonDialog
    {
        public string Filter { get; set; } = string.Empty;
        public int FilterIndex { get; set; } = 1;
        public string FileName { get; set; } = string.Empty;
        public string[] FileNames { get; set; } = [];
        public string InitialDirectory { get; set; } = string.Empty;
        public string Title { get; set; } = string.Empty;
        public string DefaultExt { get; set; } = string.Empty;
        public bool RestoreDirectory { get; set; }
        public bool AddExtension { get; set; } = true;
        public bool CheckPathExists { get; set; } = true;
        public bool ValidateNames { get; set; } = true;
        public bool DereferenceLinks { get; set; } = true;
    }

    public sealed class OpenFileDialog : FileDialog
    {
        public bool Multiselect { get; set; }
        public bool CheckFileExists { get; set; } = true;
    }

    public sealed class SaveFileDialog : FileDialog
    {
        public bool OverwritePrompt { get; set; } = true;
    }
}
