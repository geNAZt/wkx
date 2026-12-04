using System.Runtime.CompilerServices;
using System.Windows.Media;

[assembly: TypeForwardedTo(typeof(System.Windows.Int32Rect))]
[assembly: TypeForwardedTo(typeof(System.Windows.Input.Key))]
[assembly: TypeForwardedTo(typeof(System.Windows.Input.ModifierKeys))]

namespace System.Windows
{
    public enum Visibility { Visible = 0, Hidden = 1, Collapsed = 2 }
    public enum HorizontalAlignment { Left = 0, Center = 1, Right = 2, Stretch = 3 }
    public enum VerticalAlignment { Top = 0, Center = 1, Bottom = 2, Stretch = 3 }
    public enum TextAlignment { Left = 0, Right = 1, Center = 2, Justify = 3 }
    public enum TextWrapping { WrapWithOverflow = 0, NoWrap = 1, Wrap = 2 }
    public enum FlowDirection { LeftToRight = 0, RightToLeft = 1 }
    public enum RoutingStrategy { Tunnel = 0, Bubble = 1, Direct = 2 }

    [Flags]
    public enum DragDropEffects { None = 0, Copy = 1, Move = 2, Link = 4, Scroll = int.MinValue, All = -2147483641 }

    public readonly struct Thickness(double left, double top, double right, double bottom)
    {
        public Thickness(double uniformLength) : this(uniformLength, uniformLength, uniformLength, uniformLength) { }
        public double Left { get; } = left;
        public double Top { get; } = top;
        public double Right { get; } = right;
        public double Bottom { get; } = bottom;
    }

    public readonly struct CornerRadius(double topLeft, double topRight, double bottomRight, double bottomLeft)
    {
        public CornerRadius(double uniformRadius) : this(uniformRadius, uniformRadius, uniformRadius, uniformRadius) { }
        public double TopLeft { get; } = topLeft;
        public double TopRight { get; } = topRight;
        public double BottomRight { get; } = bottomRight;
        public double BottomLeft { get; } = bottomLeft;
    }

    public readonly struct FontWeight(int weight)
    {
        public int Weight { get; } = weight;
    }

    public static class FontWeights
    {
        public static FontWeight Thin => new(100);
        public static FontWeight Light => new(300);
        public static FontWeight Normal => new(400);
        public static FontWeight Medium => new(500);
        public static FontWeight SemiBold => new(600);
        public static FontWeight Bold => new(700);
    }

    public readonly struct FontStyle(int style)
    {
        public int Style { get; } = style;
    }

    public static class FontStyles
    {
        public static FontStyle Normal => new(0);
        public static FontStyle Oblique => new(1);
        public static FontStyle Italic => new(2);
    }

    public sealed class RoutedEvent
    {
        internal RoutedEvent(string name, RoutingStrategy routingStrategy, Type handlerType, Type ownerType)
        {
            Name = name;
            RoutingStrategy = routingStrategy;
            HandlerType = handlerType;
            OwnerType = ownerType;
        }
        public string Name { get; }
        public RoutingStrategy RoutingStrategy { get; }
        public Type HandlerType { get; }
        public Type OwnerType { get; }
    }

    public class RoutedEventArgs : EventArgs
    {
        public RoutedEventArgs() { }
        public RoutedEventArgs(RoutedEvent routedEvent) => RoutedEvent = routedEvent;
        public RoutedEventArgs(RoutedEvent routedEvent, object source)
        {
            RoutedEvent = routedEvent;
            Source = source;
        }
        public RoutedEvent? RoutedEvent { get; set; }
        public bool Handled { get; set; }
        public object? Source { get; set; }
        public object? OriginalSource { get; set; }
    }

    public delegate void RoutedEventHandler(object sender, RoutedEventArgs e);

    public static class EventManager
    {
        public static RoutedEvent RegisterRoutedEvent(string name, RoutingStrategy routingStrategy, Type handlerType, Type ownerType)
            => new(name, routingStrategy, handlerType, ownerType);
    }

    public sealed class DragEventArgs(IDataObject data) : RoutedEventArgs
    {
        public IDataObject Data { get; } = data;
        public DragDropEffects Effects { get; set; }
        public DragDropEffects AllowedEffects { get; set; }
    }

    public delegate void DragEventHandler(object sender, DragEventArgs e);

    public interface IDataObject
    {
        object? GetData(string format);
        object? GetData(Type format);
        bool GetDataPresent(string format);
        bool GetDataPresent(Type format);
        void SetData(string format, object data);
    }

    public sealed class DataObject : IDataObject
    {
        private readonly Dictionary<string, object> _items = new(StringComparer.Ordinal);
        public DataObject() { }
        public DataObject(object data) => _items[data.GetType().FullName ?? "object"] = data;
        public DataObject(string format, object data) => _items[format] = data;
        public object? GetData(string format) => _items.TryGetValue(format, out var v) ? v : null;
        public object? GetData(Type format) => GetData(format.FullName ?? format.Name);
        public bool GetDataPresent(string format) => _items.ContainsKey(format);
        public bool GetDataPresent(Type format) => GetDataPresent(format.FullName ?? format.Name);
        public void SetData(string format, object data) => _items[format] = data;
    }

    public static class DragDrop
    {
        public static DragDropEffects DoDragDrop(DependencyObject dragSource, object data, DragDropEffects allowedEffects)
            => DragDropEffects.None;
    }

    public class ContentElement : DependencyObject;

    public class UIElement : Visual
    {
        public static readonly DependencyProperty VisibilityProperty =
            DependencyProperty.Register(nameof(Visibility), typeof(Visibility), typeof(UIElement), new PropertyMetadata(Visibility.Visible));
        public static readonly DependencyProperty IsEnabledProperty =
            DependencyProperty.Register(nameof(IsEnabled), typeof(bool), typeof(UIElement), new PropertyMetadata(true));

        public Visibility Visibility
        {
            get => (Visibility)(GetValue(VisibilityProperty) ?? Visibility.Visible);
            set
            {
                var oldVal = Visibility;
                SetValue(VisibilityProperty, value);
                if (oldVal != value)
                {
                    IsVisibleChanged?.Invoke(
                        this,
                        new DependencyPropertyChangedEventArgs(
                            VisibilityProperty,
                            oldVal == Visibility.Visible,
                            value == Visibility.Visible));
                }
            }
        }

        public bool IsEnabled
        {
            get => (bool)(GetValue(IsEnabledProperty) ?? true);
            set => SetValue(IsEnabledProperty, value);
        }

        public bool IsVisible => Visibility == Visibility.Visible;
        public bool Focusable { get; set; } = true;
        public bool IsFocused { get; private set; }
        public bool AllowDrop { get; set; }
        public double Opacity { get; set; } = 1.0;
        public Input.CommandBindingCollection CommandBindings { get; } = [];
        public Input.InputBindingCollection InputBindings { get; } = [];

        public bool Focus()
        {
            if (!IsEnabled || !IsVisible || !Focusable) return false;
            IsFocused = true;
            RaiseGotFocus();
            return true;
        }

        public void Measure(Size availableSize) { _ = availableSize; }
        public void Arrange(Rect finalRect) { _ = finalRect; }
        public void UpdateLayout() { }
        public void InvalidateVisual() { }

        public event DragEventHandler? DragEnter;
        public event DragEventHandler? DragOver;
        public event DragEventHandler? DragLeave;
        public event DragEventHandler? Drop;
        public event RoutedEventHandler? GotFocus;
        public event RoutedEventHandler? LostFocus;
        public event DependencyPropertyChangedEventHandler? IsVisibleChanged;
#pragma warning disable CS0067
        public event DragEventHandler? PreviewDragEnter;
        public event DragEventHandler? PreviewDragOver;
        public event DragEventHandler? PreviewDragLeave;
        public event DragEventHandler? PreviewDrop;
        public event Input.MouseButtonEventHandler? PreviewMouseLeftButtonDown;
        public event Input.MouseButtonEventHandler? PreviewMouseLeftButtonUp;
        public event Input.MouseButtonEventHandler? PreviewMouseRightButtonDown;
        public event Input.MouseButtonEventHandler? PreviewMouseRightButtonUp;
        public event Input.MouseButtonEventHandler? PreviewMouseDown;
        public event Input.MouseButtonEventHandler? PreviewMouseUp;
        public event Input.MouseButtonEventHandler? MouseLeftButtonDown;
        public event Input.MouseButtonEventHandler? MouseLeftButtonUp;
        public event Input.MouseButtonEventHandler? MouseRightButtonDown;
        public event Input.MouseButtonEventHandler? MouseRightButtonUp;
        public event Input.MouseButtonEventHandler? MouseDown;
        public event Input.MouseButtonEventHandler? MouseUp;
        public event Input.MouseEventHandler? PreviewMouseMove;
        public event Input.MouseEventHandler? MouseMove;
        public event Input.MouseEventHandler? MouseEnter;
        public event Input.MouseEventHandler? MouseLeave;
        public event Input.KeyEventHandler? PreviewKeyDown;
        public event Input.KeyEventHandler? PreviewKeyUp;
        public event Input.KeyEventHandler? KeyDown;
        public event Input.KeyEventHandler? KeyUp;
#pragma warning restore CS0067

        internal void RaiseDragEnter(DragEventArgs e) => DragEnter?.Invoke(this, e);
        internal void RaiseDragOver(DragEventArgs e) => DragOver?.Invoke(this, e);
        internal void RaiseDragLeave(DragEventArgs e) => DragLeave?.Invoke(this, e);
        internal void RaiseDrop(DragEventArgs e) => Drop?.Invoke(this, e);
        internal void RaiseGotFocus() => GotFocus?.Invoke(this, new RoutedEventArgs());
        internal void RaiseLostFocus() => LostFocus?.Invoke(this, new RoutedEventArgs());

        public virtual Wkx.UiShim.UiControl BuildVirtualControl() => new Wkx.UiShim.UiPanel
        {
            Visible = IsVisible,
            Enabled = IsEnabled,
        };
    }
}

namespace System.Windows.Media
{
    public class Visual : DependencyObject;

    public readonly struct Color
    {
        public byte A { get; init; }
        public byte R { get; init; }
        public byte G { get; init; }
        public byte B { get; init; }
        public static Color FromArgb(byte a, byte r, byte g, byte b) => new() { A = a, R = r, G = g, B = b };
        public static Color FromRgb(byte r, byte g, byte b) => FromArgb(255, r, g, b);
    }

    public static class Colors
    {
        public static Color Transparent => Color.FromArgb(0, 255, 255, 255);
        public static Color AliceBlue => Color.FromRgb(0xF0, 0xF8, 0xFF);
        public static Color AntiqueWhite => Color.FromRgb(0xFA, 0xEB, 0xD7);
        public static Color Aqua => Color.FromRgb(0x00, 0xFF, 0xFF);
        public static Color Aquamarine => Color.FromRgb(0x7F, 0xFF, 0xD4);
        public static Color Azure => Color.FromRgb(0xF0, 0xFF, 0xFF);
        public static Color Beige => Color.FromRgb(0xF5, 0xF5, 0xDC);
        public static Color Bisque => Color.FromRgb(0xFF, 0xE4, 0xC4);
        public static Color Black => Color.FromRgb(0x00, 0x00, 0x00);
        public static Color BlanchedAlmond => Color.FromRgb(0xFF, 0xEB, 0xCD);
        public static Color Blue => Color.FromRgb(0x00, 0x00, 0xFF);
        public static Color BlueViolet => Color.FromRgb(0x8A, 0x2B, 0xE2);
        public static Color Brown => Color.FromRgb(0xA5, 0x2A, 0x2A);
        public static Color BurlyWood => Color.FromRgb(0xDE, 0xB8, 0x87);
        public static Color CadetBlue => Color.FromRgb(0x5F, 0x9E, 0xA0);
        public static Color Chartreuse => Color.FromRgb(0x7F, 0xFF, 0x00);
        public static Color Chocolate => Color.FromRgb(0xD2, 0x69, 0x1E);
        public static Color Coral => Color.FromRgb(0xFF, 0x7F, 0x50);
        public static Color CornflowerBlue => Color.FromRgb(0x64, 0x95, 0xED);
        public static Color Cornsilk => Color.FromRgb(0xFF, 0xF8, 0xDC);
        public static Color Crimson => Color.FromRgb(0xDC, 0x14, 0x3C);
        public static Color Cyan => Color.FromRgb(0x00, 0xFF, 0xFF);
        public static Color DarkBlue => Color.FromRgb(0x00, 0x00, 0x8B);
        public static Color DarkCyan => Color.FromRgb(0x00, 0x8B, 0x8B);
        public static Color DarkGoldenrod => Color.FromRgb(0xB8, 0x86, 0x0B);
        public static Color DarkGray => Color.FromRgb(0xA9, 0xA9, 0xA9);
        public static Color DarkGreen => Color.FromRgb(0x00, 0x64, 0x00);
        public static Color DarkKhaki => Color.FromRgb(0xBD, 0xB7, 0x6B);
        public static Color DarkMagenta => Color.FromRgb(0x8B, 0x00, 0x8B);
        public static Color DarkOliveGreen => Color.FromRgb(0x55, 0x6B, 0x2F);
        public static Color DarkOrange => Color.FromRgb(0xFF, 0x8C, 0x00);
        public static Color DarkOrchid => Color.FromRgb(0x99, 0x32, 0xCC);
        public static Color DarkRed => Color.FromRgb(0x8B, 0x00, 0x00);
        public static Color DarkSalmon => Color.FromRgb(0xE9, 0x96, 0x7A);
        public static Color DarkSeaGreen => Color.FromRgb(0x8F, 0xBC, 0x8F);
        public static Color DarkSlateBlue => Color.FromRgb(0x48, 0x3D, 0x8B);
        public static Color DarkSlateGray => Color.FromRgb(0x2F, 0x4F, 0x4F);
        public static Color DarkTurquoise => Color.FromRgb(0x00, 0xCE, 0xD1);
        public static Color DarkViolet => Color.FromRgb(0x94, 0x00, 0xD3);
        public static Color DeepPink => Color.FromRgb(0xFF, 0x14, 0x93);
        public static Color DeepSkyBlue => Color.FromRgb(0x00, 0xBF, 0xFF);
        public static Color DimGray => Color.FromRgb(0x69, 0x69, 0x69);
        public static Color DodgerBlue => Color.FromRgb(0x1E, 0x90, 0xFF);
        public static Color Firebrick => Color.FromRgb(0xB2, 0x22, 0x22);
        public static Color FloralWhite => Color.FromRgb(0xFF, 0xFA, 0xF0);
        public static Color ForestGreen => Color.FromRgb(0x22, 0x8B, 0x22);
        public static Color Fuchsia => Color.FromRgb(0xFF, 0x00, 0xFF);
        public static Color Gainsboro => Color.FromRgb(0xDC, 0xDC, 0xDC);
        public static Color GhostWhite => Color.FromRgb(0xF8, 0xF8, 0xFF);
        public static Color Gold => Color.FromRgb(0xFF, 0xD7, 0x00);
        public static Color Goldenrod => Color.FromRgb(0xDA, 0xA5, 0x20);
        public static Color Gray => Color.FromRgb(0x80, 0x80, 0x80);
        public static Color Green => Color.FromRgb(0x00, 0x80, 0x00);
        public static Color GreenYellow => Color.FromRgb(0xAD, 0xFF, 0x2F);
        public static Color Honeydew => Color.FromRgb(0xF0, 0xFF, 0xF0);
        public static Color HotPink => Color.FromRgb(0xFF, 0x69, 0xB4);
        public static Color IndianRed => Color.FromRgb(0xCD, 0x5C, 0x5C);
        public static Color Indigo => Color.FromRgb(0x4B, 0x00, 0x82);
        public static Color Ivory => Color.FromRgb(0xFF, 0xFF, 0xF0);
        public static Color Khaki => Color.FromRgb(0xF0, 0xE6, 0x8C);
        public static Color Lavender => Color.FromRgb(0xE6, 0xE6, 0xFA);
        public static Color LavenderBlush => Color.FromRgb(0xFF, 0xF0, 0xF5);
        public static Color LawnGreen => Color.FromRgb(0x7C, 0xFC, 0x00);
        public static Color LemonChiffon => Color.FromRgb(0xFF, 0xFA, 0xCD);
        public static Color LightBlue => Color.FromRgb(0xAD, 0xD8, 0xE6);
        public static Color LightCoral => Color.FromRgb(0xF0, 0x80, 0x80);
        public static Color LightCyan => Color.FromRgb(0xE0, 0xFF, 0xFF);
        public static Color LightGoldenrodYellow => Color.FromRgb(0xFA, 0xFA, 0xD2);
        public static Color LightGray => Color.FromRgb(0xD3, 0xD3, 0xD3);
        public static Color LightGreen => Color.FromRgb(0x90, 0xEE, 0x90);
        public static Color LightPink => Color.FromRgb(0xFF, 0xB6, 0xC1);
        public static Color LightSalmon => Color.FromRgb(0xFF, 0xA0, 0x7A);
        public static Color LightSeaGreen => Color.FromRgb(0x20, 0xB2, 0xAA);
        public static Color LightSkyBlue => Color.FromRgb(0x87, 0xCE, 0xFA);
        public static Color LightSlateGray => Color.FromRgb(0x77, 0x88, 0x99);
        public static Color LightSteelBlue => Color.FromRgb(0xB0, 0xC4, 0xDE);
        public static Color LightYellow => Color.FromRgb(0xFF, 0xFF, 0xE0);
        public static Color Lime => Color.FromRgb(0x00, 0xFF, 0x00);
        public static Color LimeGreen => Color.FromRgb(0x32, 0xCD, 0x32);
        public static Color Linen => Color.FromRgb(0xFA, 0xF0, 0xE6);
        public static Color Magenta => Color.FromRgb(0xFF, 0x00, 0xFF);
        public static Color Maroon => Color.FromRgb(0x80, 0x00, 0x00);
        public static Color MediumAquamarine => Color.FromRgb(0x66, 0xCD, 0xAA);
        public static Color MediumBlue => Color.FromRgb(0x00, 0x00, 0xCD);
        public static Color MediumOrchid => Color.FromRgb(0xBA, 0x55, 0xD3);
        public static Color MediumPurple => Color.FromRgb(0x93, 0x70, 0xDB);
        public static Color MediumSeaGreen => Color.FromRgb(0x3C, 0xB3, 0x71);
        public static Color MediumSlateBlue => Color.FromRgb(0x7B, 0x68, 0xEE);
        public static Color MediumSpringGreen => Color.FromRgb(0x00, 0xFA, 0x9A);
        public static Color MediumTurquoise => Color.FromRgb(0x48, 0xD1, 0xCC);
        public static Color MediumVioletRed => Color.FromRgb(0xC7, 0x15, 0x85);
        public static Color MidnightBlue => Color.FromRgb(0x19, 0x19, 0x70);
        public static Color MintCream => Color.FromRgb(0xF5, 0xFF, 0xFA);
        public static Color MistyRose => Color.FromRgb(0xFF, 0xE4, 0xE1);
        public static Color Moccasin => Color.FromRgb(0xFF, 0xE4, 0xB5);
        public static Color NavajoWhite => Color.FromRgb(0xFF, 0xDE, 0xAD);
        public static Color Navy => Color.FromRgb(0x00, 0x00, 0x80);
        public static Color OldLace => Color.FromRgb(0xFD, 0xF5, 0xE6);
        public static Color Olive => Color.FromRgb(0x80, 0x80, 0x00);
        public static Color OliveDrab => Color.FromRgb(0x6B, 0x8E, 0x23);
        public static Color Orange => Color.FromRgb(0xFF, 0xA5, 0x00);
        public static Color OrangeRed => Color.FromRgb(0xFF, 0x45, 0x00);
        public static Color Orchid => Color.FromRgb(0xDA, 0x70, 0xD6);
        public static Color PaleGoldenrod => Color.FromRgb(0xEE, 0xE8, 0xAA);
        public static Color PaleGreen => Color.FromRgb(0x98, 0xFB, 0x98);
        public static Color PaleTurquoise => Color.FromRgb(0xAF, 0xEE, 0xEE);
        public static Color PaleVioletRed => Color.FromRgb(0xDB, 0x70, 0x93);
        public static Color PapayaWhip => Color.FromRgb(0xFF, 0xEF, 0xD5);
        public static Color PeachPuff => Color.FromRgb(0xFF, 0xDA, 0xB9);
        public static Color Peru => Color.FromRgb(0xCD, 0x85, 0x3F);
        public static Color Pink => Color.FromRgb(0xFF, 0xC0, 0xCB);
        public static Color Plum => Color.FromRgb(0xDD, 0xA0, 0xDD);
        public static Color PowderBlue => Color.FromRgb(0xB0, 0xE0, 0xE6);
        public static Color Purple => Color.FromRgb(0x80, 0x00, 0x80);
        public static Color Red => Color.FromRgb(0xFF, 0x00, 0x00);
        public static Color RosyBrown => Color.FromRgb(0xBC, 0x8F, 0x8F);
        public static Color RoyalBlue => Color.FromRgb(0x41, 0x69, 0xE1);
        public static Color SaddleBrown => Color.FromRgb(0x8B, 0x45, 0x13);
        public static Color Salmon => Color.FromRgb(0xFA, 0x80, 0x72);
        public static Color SandyBrown => Color.FromRgb(0xF4, 0xA4, 0x60);
        public static Color SeaGreen => Color.FromRgb(0x2E, 0x8B, 0x57);
        public static Color SeaShell => Color.FromRgb(0xFF, 0xF5, 0xEE);
        public static Color Sienna => Color.FromRgb(0xA0, 0x52, 0x2D);
        public static Color Silver => Color.FromRgb(0xC0, 0xC0, 0xC0);
        public static Color SkyBlue => Color.FromRgb(0x87, 0xCE, 0xEB);
        public static Color SlateBlue => Color.FromRgb(0x6A, 0x5A, 0xCD);
        public static Color SlateGray => Color.FromRgb(0x70, 0x80, 0x90);
        public static Color Snow => Color.FromRgb(0xFF, 0xFA, 0xFA);
        public static Color SpringGreen => Color.FromRgb(0x00, 0xFF, 0x7F);
        public static Color SteelBlue => Color.FromRgb(0x46, 0x82, 0xB4);
        public static Color Tan => Color.FromRgb(0xD2, 0xB4, 0x8C);
        public static Color Teal => Color.FromRgb(0x00, 0x80, 0x80);
        public static Color Thistle => Color.FromRgb(0xD8, 0xBF, 0xD8);
        public static Color Tomato => Color.FromRgb(0xFF, 0x63, 0x47);
        public static Color Turquoise => Color.FromRgb(0x40, 0xE0, 0xD0);
        public static Color Violet => Color.FromRgb(0xEE, 0x82, 0xEE);
        public static Color Wheat => Color.FromRgb(0xF5, 0xDE, 0xB3);
        public static Color White => Color.FromRgb(0xFF, 0xFF, 0xFF);
        public static Color WhiteSmoke => Color.FromRgb(0xF5, 0xF5, 0xF5);
        public static Color Yellow => Color.FromRgb(0xFF, 0xFF, 0x00);
        public static Color YellowGreen => Color.FromRgb(0x9A, 0xCD, 0x32);
    }

    public abstract class Brush : Freezable;

    public class SolidColorBrush : Brush
    {
        public SolidColorBrush() { }
        public SolidColorBrush(Color color) => Color = color;
        public Color Color { get; set; }
        protected override Freezable CreateInstanceCore() => new SolidColorBrush(Color);
    }

    public static class Brushes
    {
        public static SolidColorBrush Transparent => new(Colors.Transparent);
        public static SolidColorBrush AliceBlue => new(Colors.AliceBlue);
        public static SolidColorBrush AntiqueWhite => new(Colors.AntiqueWhite);
        public static SolidColorBrush Aqua => new(Colors.Aqua);
        public static SolidColorBrush Aquamarine => new(Colors.Aquamarine);
        public static SolidColorBrush Azure => new(Colors.Azure);
        public static SolidColorBrush Beige => new(Colors.Beige);
        public static SolidColorBrush Bisque => new(Colors.Bisque);
        public static SolidColorBrush Black => new(Colors.Black);
        public static SolidColorBrush BlanchedAlmond => new(Colors.BlanchedAlmond);
        public static SolidColorBrush Blue => new(Colors.Blue);
        public static SolidColorBrush BlueViolet => new(Colors.BlueViolet);
        public static SolidColorBrush Brown => new(Colors.Brown);
        public static SolidColorBrush BurlyWood => new(Colors.BurlyWood);
        public static SolidColorBrush CadetBlue => new(Colors.CadetBlue);
        public static SolidColorBrush Chartreuse => new(Colors.Chartreuse);
        public static SolidColorBrush Chocolate => new(Colors.Chocolate);
        public static SolidColorBrush Coral => new(Colors.Coral);
        public static SolidColorBrush CornflowerBlue => new(Colors.CornflowerBlue);
        public static SolidColorBrush Cornsilk => new(Colors.Cornsilk);
        public static SolidColorBrush Crimson => new(Colors.Crimson);
        public static SolidColorBrush Cyan => new(Colors.Cyan);
        public static SolidColorBrush DarkBlue => new(Colors.DarkBlue);
        public static SolidColorBrush DarkCyan => new(Colors.DarkCyan);
        public static SolidColorBrush DarkGoldenrod => new(Colors.DarkGoldenrod);
        public static SolidColorBrush DarkGray => new(Colors.DarkGray);
        public static SolidColorBrush DarkGreen => new(Colors.DarkGreen);
        public static SolidColorBrush DarkKhaki => new(Colors.DarkKhaki);
        public static SolidColorBrush DarkMagenta => new(Colors.DarkMagenta);
        public static SolidColorBrush DarkOliveGreen => new(Colors.DarkOliveGreen);
        public static SolidColorBrush DarkOrange => new(Colors.DarkOrange);
        public static SolidColorBrush DarkOrchid => new(Colors.DarkOrchid);
        public static SolidColorBrush DarkRed => new(Colors.DarkRed);
        public static SolidColorBrush DarkSalmon => new(Colors.DarkSalmon);
        public static SolidColorBrush DarkSeaGreen => new(Colors.DarkSeaGreen);
        public static SolidColorBrush DarkSlateBlue => new(Colors.DarkSlateBlue);
        public static SolidColorBrush DarkSlateGray => new(Colors.DarkSlateGray);
        public static SolidColorBrush DarkTurquoise => new(Colors.DarkTurquoise);
        public static SolidColorBrush DarkViolet => new(Colors.DarkViolet);
        public static SolidColorBrush DeepPink => new(Colors.DeepPink);
        public static SolidColorBrush DeepSkyBlue => new(Colors.DeepSkyBlue);
        public static SolidColorBrush DimGray => new(Colors.DimGray);
        public static SolidColorBrush DodgerBlue => new(Colors.DodgerBlue);
        public static SolidColorBrush Firebrick => new(Colors.Firebrick);
        public static SolidColorBrush FloralWhite => new(Colors.FloralWhite);
        public static SolidColorBrush ForestGreen => new(Colors.ForestGreen);
        public static SolidColorBrush Fuchsia => new(Colors.Fuchsia);
        public static SolidColorBrush Gainsboro => new(Colors.Gainsboro);
        public static SolidColorBrush GhostWhite => new(Colors.GhostWhite);
        public static SolidColorBrush Gold => new(Colors.Gold);
        public static SolidColorBrush Goldenrod => new(Colors.Goldenrod);
        public static SolidColorBrush Gray => new(Colors.Gray);
        public static SolidColorBrush Green => new(Colors.Green);
        public static SolidColorBrush GreenYellow => new(Colors.GreenYellow);
        public static SolidColorBrush Honeydew => new(Colors.Honeydew);
        public static SolidColorBrush HotPink => new(Colors.HotPink);
        public static SolidColorBrush IndianRed => new(Colors.IndianRed);
        public static SolidColorBrush Indigo => new(Colors.Indigo);
        public static SolidColorBrush Ivory => new(Colors.Ivory);
        public static SolidColorBrush Khaki => new(Colors.Khaki);
        public static SolidColorBrush Lavender => new(Colors.Lavender);
        public static SolidColorBrush LavenderBlush => new(Colors.LavenderBlush);
        public static SolidColorBrush LawnGreen => new(Colors.LawnGreen);
        public static SolidColorBrush LemonChiffon => new(Colors.LemonChiffon);
        public static SolidColorBrush LightBlue => new(Colors.LightBlue);
        public static SolidColorBrush LightCoral => new(Colors.LightCoral);
        public static SolidColorBrush LightCyan => new(Colors.LightCyan);
        public static SolidColorBrush LightGoldenrodYellow => new(Colors.LightGoldenrodYellow);
        public static SolidColorBrush LightGray => new(Colors.LightGray);
        public static SolidColorBrush LightGreen => new(Colors.LightGreen);
        public static SolidColorBrush LightPink => new(Colors.LightPink);
        public static SolidColorBrush LightSalmon => new(Colors.LightSalmon);
        public static SolidColorBrush LightSeaGreen => new(Colors.LightSeaGreen);
        public static SolidColorBrush LightSkyBlue => new(Colors.LightSkyBlue);
        public static SolidColorBrush LightSlateGray => new(Colors.LightSlateGray);
        public static SolidColorBrush LightSteelBlue => new(Colors.LightSteelBlue);
        public static SolidColorBrush LightYellow => new(Colors.LightYellow);
        public static SolidColorBrush Lime => new(Colors.Lime);
        public static SolidColorBrush LimeGreen => new(Colors.LimeGreen);
        public static SolidColorBrush Linen => new(Colors.Linen);
        public static SolidColorBrush Magenta => new(Colors.Magenta);
        public static SolidColorBrush Maroon => new(Colors.Maroon);
        public static SolidColorBrush MediumAquamarine => new(Colors.MediumAquamarine);
        public static SolidColorBrush MediumBlue => new(Colors.MediumBlue);
        public static SolidColorBrush MediumOrchid => new(Colors.MediumOrchid);
        public static SolidColorBrush MediumPurple => new(Colors.MediumPurple);
        public static SolidColorBrush MediumSeaGreen => new(Colors.MediumSeaGreen);
        public static SolidColorBrush MediumSlateBlue => new(Colors.MediumSlateBlue);
        public static SolidColorBrush MediumSpringGreen => new(Colors.MediumSpringGreen);
        public static SolidColorBrush MediumTurquoise => new(Colors.MediumTurquoise);
        public static SolidColorBrush MediumVioletRed => new(Colors.MediumVioletRed);
        public static SolidColorBrush MidnightBlue => new(Colors.MidnightBlue);
        public static SolidColorBrush MintCream => new(Colors.MintCream);
        public static SolidColorBrush MistyRose => new(Colors.MistyRose);
        public static SolidColorBrush Moccasin => new(Colors.Moccasin);
        public static SolidColorBrush NavajoWhite => new(Colors.NavajoWhite);
        public static SolidColorBrush Navy => new(Colors.Navy);
        public static SolidColorBrush OldLace => new(Colors.OldLace);
        public static SolidColorBrush Olive => new(Colors.Olive);
        public static SolidColorBrush OliveDrab => new(Colors.OliveDrab);
        public static SolidColorBrush Orange => new(Colors.Orange);
        public static SolidColorBrush OrangeRed => new(Colors.OrangeRed);
        public static SolidColorBrush Orchid => new(Colors.Orchid);
        public static SolidColorBrush PaleGoldenrod => new(Colors.PaleGoldenrod);
        public static SolidColorBrush PaleGreen => new(Colors.PaleGreen);
        public static SolidColorBrush PaleTurquoise => new(Colors.PaleTurquoise);
        public static SolidColorBrush PaleVioletRed => new(Colors.PaleVioletRed);
        public static SolidColorBrush PapayaWhip => new(Colors.PapayaWhip);
        public static SolidColorBrush PeachPuff => new(Colors.PeachPuff);
        public static SolidColorBrush Peru => new(Colors.Peru);
        public static SolidColorBrush Pink => new(Colors.Pink);
        public static SolidColorBrush Plum => new(Colors.Plum);
        public static SolidColorBrush PowderBlue => new(Colors.PowderBlue);
        public static SolidColorBrush Purple => new(Colors.Purple);
        public static SolidColorBrush Red => new(Colors.Red);
        public static SolidColorBrush RosyBrown => new(Colors.RosyBrown);
        public static SolidColorBrush RoyalBlue => new(Colors.RoyalBlue);
        public static SolidColorBrush SaddleBrown => new(Colors.SaddleBrown);
        public static SolidColorBrush Salmon => new(Colors.Salmon);
        public static SolidColorBrush SandyBrown => new(Colors.SandyBrown);
        public static SolidColorBrush SeaGreen => new(Colors.SeaGreen);
        public static SolidColorBrush SeaShell => new(Colors.SeaShell);
        public static SolidColorBrush Sienna => new(Colors.Sienna);
        public static SolidColorBrush Silver => new(Colors.Silver);
        public static SolidColorBrush SkyBlue => new(Colors.SkyBlue);
        public static SolidColorBrush SlateBlue => new(Colors.SlateBlue);
        public static SolidColorBrush SlateGray => new(Colors.SlateGray);
        public static SolidColorBrush Snow => new(Colors.Snow);
        public static SolidColorBrush SpringGreen => new(Colors.SpringGreen);
        public static SolidColorBrush SteelBlue => new(Colors.SteelBlue);
        public static SolidColorBrush Tan => new(Colors.Tan);
        public static SolidColorBrush Teal => new(Colors.Teal);
        public static SolidColorBrush Thistle => new(Colors.Thistle);
        public static SolidColorBrush Tomato => new(Colors.Tomato);
        public static SolidColorBrush Turquoise => new(Colors.Turquoise);
        public static SolidColorBrush Violet => new(Colors.Violet);
        public static SolidColorBrush Wheat => new(Colors.Wheat);
        public static SolidColorBrush White => new(Colors.White);
        public static SolidColorBrush WhiteSmoke => new(Colors.WhiteSmoke);
        public static SolidColorBrush Yellow => new(Colors.Yellow);
        public static SolidColorBrush YellowGreen => new(Colors.YellowGreen);
    }

    public sealed class FontFamily(string familyName)
    {
        public string Source { get; } = familyName;
    }

    public abstract class ImageSource : Freezable;

    public readonly struct PixelFormat
    {
        internal PixelFormat(string name, int bitsPerPixel)
        {
            Name = name;
            BitsPerPixel = bitsPerPixel;
        }
        internal string Name { get; }
        public int BitsPerPixel { get; }
        public override string ToString() => Name;
    }

    public static class PixelFormats
    {
        public static PixelFormat Default => new("Default", 32);
        public static PixelFormat Bgra32 => new("Bgra32", 32);
        public static PixelFormat Bgr32 => new("Bgr32", 32);
        public static PixelFormat Bgr24 => new("Bgr24", 24);
        public static PixelFormat Rgb24 => new("Rgb24", 24);
        public static PixelFormat Indexed1 => new("Indexed1", 1);
        public static PixelFormat Indexed4 => new("Indexed4", 4);
        public static PixelFormat Indexed8 => new("Indexed8", 8);
        public static PixelFormat Gray8 => new("Gray8", 8);
        public static PixelFormat BlackWhite => new("BlackWhite", 1);
    }

    public sealed class DrawingContext;

    public enum Stretch { None = 0, Fill = 1, Uniform = 2, UniformToFill = 3 }
    public enum BitmapScalingMode { Unspecified = 0, LowQuality = 1, HighQuality = 2, NearestNeighbor = 3 }

    public static class RenderOptions
    {
        public static void SetBitmapScalingMode(DependencyObject target, BitmapScalingMode mode) { }
    }
}

namespace System.Windows.Input
{
    public class RoutedCommand : ICommand
    {
        public RoutedCommand() { }
        public RoutedCommand(string name, Type ownerType)
        {
            Name = name;
            OwnerType = ownerType;
        }
        public RoutedCommand(string name, Type ownerType, InputGestureCollection inputGestures)
            : this(name, ownerType) => InputGestures = inputGestures;
        public string Name { get; } = string.Empty;
        public Type? OwnerType { get; }
        public InputGestureCollection InputGestures { get; } = [];
        public event EventHandler? CanExecuteChanged { add { } remove { } }
        public bool CanExecute(object? parameter) => true;
        public void Execute(object? parameter) { }
    }

    public class RoutedUICommand : RoutedCommand
    {
        public RoutedUICommand() { }
        public RoutedUICommand(string text, string name, Type ownerType) : base(name, ownerType) => Text = text;
        public RoutedUICommand(string text, string name, Type ownerType, InputGestureCollection inputGestures)
            : base(name, ownerType, inputGestures) => Text = text;
        public string Text { get; set; } = string.Empty;
    }

    public enum MouseButton { Left = 0, Middle = 1, Right = 2, XButton1 = 3, XButton2 = 4 }
    public enum MouseButtonState { Released = 0, Pressed = 1 }

    public class InputEventArgs : RoutedEventArgs;
    public class KeyEventArgs(Key key) : InputEventArgs { public Key Key { get; } = key; }
    public delegate void KeyEventHandler(object sender, KeyEventArgs e);

    public class MouseEventArgs : InputEventArgs;
    public delegate void MouseEventHandler(object sender, MouseEventArgs e);

    public sealed class MouseButtonEventArgs(MouseButton button) : MouseEventArgs
    {
        public MouseButton ChangedButton { get; } = button;
        public int ClickCount { get; set; } = 1;
    }
    public delegate void MouseButtonEventHandler(object sender, MouseButtonEventArgs e);

    public sealed class ExecutedRoutedEventArgs : RoutedEventArgs
    {
        public ICommand? Command { get; init; }
        public object? Parameter { get; init; }
    }

    public delegate void ExecutedRoutedEventHandler(object sender, ExecutedRoutedEventArgs e);

    public sealed class CanExecuteRoutedEventArgs : RoutedEventArgs
    {
        public ICommand? Command { get; init; }
        public bool CanExecute { get; set; }
        public object? Parameter { get; init; }
    }

    public delegate void CanExecuteRoutedEventHandler(object sender, CanExecuteRoutedEventArgs e);

    public class CommandBinding
    {
        public CommandBinding() { }
        public CommandBinding(ICommand command) => Command = command;
        public CommandBinding(ICommand command, ExecutedRoutedEventHandler executed)
        {
            Command = command;
            Executed += executed;
        }
        public CommandBinding(ICommand command, ExecutedRoutedEventHandler executed, CanExecuteRoutedEventHandler canExecute)
            : this(command, executed) => CanExecute += canExecute;

        public ICommand? Command { get; set; }
#pragma warning disable CS0067
        public event ExecutedRoutedEventHandler? Executed;
        public event ExecutedRoutedEventHandler? PreviewExecuted;
        public event CanExecuteRoutedEventHandler? CanExecute;
        public event CanExecuteRoutedEventHandler? PreviewCanExecute;
#pragma warning restore CS0067
    }

    public class CommandBindingCollection : List<CommandBinding>
    {
        public new int Add(CommandBinding commandBinding)
        {
            base.Add(commandBinding);
            return Count - 1;
        }
    }

    public abstract class InputGesture
    {
        public virtual bool Matches(object targetElement, InputEventArgs inputEventArgs) => false;
    }

    public class KeyGesture : InputGesture
    {
        public KeyGesture(Key key) : this(key, ModifierKeys.None) { }
        public KeyGesture(Key key, ModifierKeys modifiers) { Key = key; Modifiers = modifiers; }
        public KeyGesture(Key key, ModifierKeys modifiers, string displayString) : this(key, modifiers) => DisplayString = displayString;
        public Key Key { get; }
        public ModifierKeys Modifiers { get; }
        public string DisplayString { get; } = string.Empty;
    }

    public class InputGestureCollection : List<InputGesture>
    {
        public new int Add(InputGesture inputGesture)
        {
            base.Add(inputGesture);
            return Count - 1;
        }
    }

    public class InputBinding
    {
        public InputBinding() { }
        public InputBinding(ICommand command, InputGesture gesture)
        {
            Command = command;
            Gesture = gesture;
        }
        public ICommand? Command { get; set; }
        public object? CommandParameter { get; set; }
        public IInputElement? CommandTarget { get; set; }
        public InputGesture? Gesture { get; set; }
    }

    public interface IInputElement;

    public class InputBindingCollection : List<InputBinding>
    {
        public new int Add(InputBinding inputBinding)
        {
            base.Add(inputBinding);
            return Count - 1;
        }
    }

    public static class Keyboard
    {
        public static ModifierKeys Modifiers => ModifierKeys.None;
    }

    public sealed class Cursor;

    public static class Cursors
    {
        public static Cursor Arrow => new();
        public static Cursor Wait => new();
        public static Cursor Hand => new();
    }

    public static class CommandManager
    {
        public static event EventHandler? RequerySuggested { add { } remove { } }
        public static void InvalidateRequerySuggested() { }
    }
}
