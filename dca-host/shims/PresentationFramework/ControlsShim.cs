using System.Collections;
using System.Collections.ObjectModel;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;

namespace System.Windows.Controls
{
    public enum Orientation { Horizontal = 0, Vertical = 1 }
    public enum Dock { Left = 0, Top = 1, Right = 2, Bottom = 3 }
    public enum ScrollBarVisibility { Disabled = 0, Auto = 1, Hidden = 2, Visible = 3 }
    public enum SelectionMode { Single = 0, Multiple = 1, Extended = 2 }
    public enum DataGridSelectionMode { Single = 0, Extended = 1 }

    public class SelectionChangedEventArgs(IList removedItems, IList addedItems) : RoutedEventArgs
    {
        public IList RemovedItems { get; } = removedItems;
        public IList AddedItems { get; } = addedItems;
    }
    public delegate void SelectionChangedEventHandler(object sender, SelectionChangedEventArgs e);

    public class TextChangedEventArgs : RoutedEventArgs;
    public delegate void TextChangedEventHandler(object sender, TextChangedEventArgs e);

    public class Control : FrameworkElement
    {
        public Brush? Background { get; set; }
        public Brush? Foreground { get; set; }
        public Brush? BorderBrush { get; set; }
        public Thickness BorderThickness { get; set; }
        public Thickness Padding { get; set; }
        public FontFamily? FontFamily { get; set; }
        public double FontSize { get; set; } = 12.0;
        public FontWeight FontWeight { get; set; } = FontWeights.Normal;
        public FontStyle FontStyle { get; set; } = FontStyles.Normal;
        public HorizontalAlignment HorizontalContentAlignment { get; set; }
        public VerticalAlignment VerticalContentAlignment { get; set; }
        public int TabIndex { get; set; }
        public bool IsTabStop { get; set; } = true;
    }

    public class ContentControl : Control
    {
        public static readonly DependencyProperty ContentProperty =
            DependencyProperty.Register(nameof(Content), typeof(object), typeof(ContentControl));

        public object? Content
        {
            get => GetValue(ContentProperty);
            set => SetValue(ContentProperty, value);
        }

        public DataTemplate? ContentTemplate { get; set; }

        public override Wkx.UiShim.UiControl BuildVirtualControl()
        {
            if (Content is UIElement el)
            {
                var panel = new Wkx.UiShim.UiPanel { Visible = IsVisible, Enabled = IsEnabled };
                panel.Children.Add(el.BuildVirtualControl());
                return panel;
            }
            return new Wkx.UiShim.UiLabel
            {
                Text = Content?.ToString(),
                Visible = IsVisible,
                Enabled = IsEnabled,
            };
        }
    }

    public class HeaderedContentControl : ContentControl
    {
        public static readonly DependencyProperty HeaderProperty =
            DependencyProperty.Register(nameof(Header), typeof(object), typeof(HeaderedContentControl));

        public object? Header
        {
            get => GetValue(HeaderProperty);
            set => SetValue(HeaderProperty, value);
        }
    }

    public class UserControl : ContentControl
    {
        public Wkx.UiShim.UiControl ToVirtualControl() => HydratedBamlControl ?? BuildVirtualControl();
    }

    public class ItemCollection : ObservableCollection<object?>, IEnumerable<object?>, IEnumerable
    {
        private readonly object _sync = new();

        public new int Add(object? newItem)
        {
            lock (_sync)
            {
                base.Add(newItem);
                return Count - 1;
            }
        }

        public new void Clear()
        {
            lock (_sync) base.Clear();
        }

        public new bool Contains(object? containItem)
        {
            lock (_sync) return base.Contains(containItem);
        }

        public new int IndexOf(object? item)
        {
            lock (_sync) return base.IndexOf(item);
        }

        public new void Insert(int insertIndex, object? insertItem)
        {
            lock (_sync) base.Insert(insertIndex, insertItem);
        }

        public new void Remove(object? removeItem)
        {
            lock (_sync) base.Remove(removeItem);
        }

        public new void RemoveAt(int removeIndex)
        {
            lock (_sync) base.RemoveAt(removeIndex);
        }

        protected override void InsertItem(int index, object? item)
        {
            lock (_sync) base.InsertItem(index, item);
        }

        protected override void RemoveItem(int index)
        {
            lock (_sync) base.RemoveItem(index);
        }

        protected override void SetItem(int index, object? item)
        {
            lock (_sync) base.SetItem(index, item);
        }

        protected override void ClearItems()
        {
            lock (_sync) base.ClearItems();
        }

        public new IEnumerator<object?> GetEnumerator()
        {
            object?[] snapshot;
            lock (_sync)
            {
                snapshot = new object?[Count];
                CopyTo(snapshot, 0);
            }
            return ((IEnumerable<object?>)snapshot).GetEnumerator();
        }

        IEnumerator<object?> IEnumerable<object?>.GetEnumerator() => GetEnumerator();

        IEnumerator IEnumerable.GetEnumerator() => GetEnumerator();
    }

    public class ItemsControl : Control
    {
        public ItemCollection Items { get; } = [];
        public IEnumerable? ItemsSource { get; set; }
        public DataTemplate? ItemTemplate { get; set; }
        public string? DisplayMemberPath { get; set; }
    }

    public class UIElementCollection : ObservableCollection<UIElement>
    {
        private readonly FrameworkElement _owner;
        public UIElementCollection(UIElement visualParent, FrameworkElement logicalParent)
        {
            _owner = logicalParent;
            _ = visualParent;
        }
        protected override void InsertItem(int index, UIElement item)
        {
            if (item is FrameworkElement fe) fe.Parent = _owner;
            base.InsertItem(index, item);
        }
    }

    public abstract class Panel : FrameworkElement
    {
        protected Panel() => Children = new UIElementCollection(this, this);
        public UIElementCollection Children { get; }
        public Brush? Background { get; set; }

        protected void AppendVirtualChildren(Wkx.UiShim.UiControl target)
        {
            foreach (var child in Children)
            {
                target.Children.Add(child.BuildVirtualControl());
            }
        }
    }

    public class RowDefinition
    {
        public GridLength Height { get; set; } = new(1, GridUnitType.Star);
        public double MinHeight { get; set; }
        public double MaxHeight { get; set; } = double.PositiveInfinity;
    }

    public class ColumnDefinition
    {
        public GridLength Width { get; set; } = new(1, GridUnitType.Star);
        public double MinWidth { get; set; }
        public double MaxWidth { get; set; } = double.PositiveInfinity;
    }

    public class RowDefinitionCollection : List<RowDefinition>;
    public class ColumnDefinitionCollection : List<ColumnDefinition>;

    public class Grid : Panel
    {
        public static readonly DependencyProperty RowProperty =
            DependencyProperty.RegisterAttached("Row", typeof(int), typeof(Grid), new PropertyMetadata(0));
        public static readonly DependencyProperty ColumnProperty =
            DependencyProperty.RegisterAttached("Column", typeof(int), typeof(Grid), new PropertyMetadata(0));
        public static readonly DependencyProperty RowSpanProperty =
            DependencyProperty.RegisterAttached("RowSpan", typeof(int), typeof(Grid), new PropertyMetadata(1));
        public static readonly DependencyProperty ColumnSpanProperty =
            DependencyProperty.RegisterAttached("ColumnSpan", typeof(int), typeof(Grid), new PropertyMetadata(1));

        public RowDefinitionCollection RowDefinitions { get; } = [];
        public ColumnDefinitionCollection ColumnDefinitions { get; } = [];

        public static void SetRow(UIElement element, int value) => element.SetValue(RowProperty, value);
        public static int GetRow(UIElement element) => (int)(element.GetValue(RowProperty) ?? 0);
        public static void SetColumn(UIElement element, int value) => element.SetValue(ColumnProperty, value);
        public static int GetColumn(UIElement element) => (int)(element.GetValue(ColumnProperty) ?? 0);
        public static void SetRowSpan(UIElement element, int value) => element.SetValue(RowSpanProperty, value);
        public static int GetRowSpan(UIElement element) => (int)(element.GetValue(RowSpanProperty) ?? 1);
        public static void SetColumnSpan(UIElement element, int value) => element.SetValue(ColumnSpanProperty, value);
        public static int GetColumnSpan(UIElement element) => (int)(element.GetValue(ColumnSpanProperty) ?? 1);

        public override Wkx.UiShim.UiControl BuildVirtualControl()
        {
            var g = new Wkx.UiShim.UiGrid { Visible = IsVisible, Enabled = IsEnabled };
            AppendVirtualChildren(g);
            return g;
        }
    }

    public class StackPanel : Panel
    {
        public Orientation Orientation { get; set; } = Orientation.Vertical;
        public override Wkx.UiShim.UiControl BuildVirtualControl()
        {
            var s = new Wkx.UiShim.UiStack { Visible = IsVisible, Enabled = IsEnabled };
            AppendVirtualChildren(s);
            return s;
        }
    }

    public class DockPanel : Panel
    {
        public static readonly DependencyProperty DockProperty =
            DependencyProperty.RegisterAttached("Dock", typeof(Dock), typeof(DockPanel), new PropertyMetadata(Dock.Left));
        public bool LastChildFill { get; set; } = true;
        public static void SetDock(UIElement element, Dock dock) => element.SetValue(DockProperty, dock);
        public static Dock GetDock(UIElement element) => (Dock)(element.GetValue(DockProperty) ?? Dock.Left);
        public override Wkx.UiShim.UiControl BuildVirtualControl()
        {
            var s = new Wkx.UiShim.UiStack { Visible = IsVisible, Enabled = IsEnabled };
            AppendVirtualChildren(s);
            return s;
        }
    }

    public class WrapPanel : Panel
    {
        public Orientation Orientation { get; set; } = Orientation.Horizontal;
        public override Wkx.UiShim.UiControl BuildVirtualControl()
        {
            var g = new Wkx.UiShim.UiGrid { Visible = IsVisible, Enabled = IsEnabled };
            AppendVirtualChildren(g);
            return g;
        }
    }

    public class Canvas : Panel
    {
        public static readonly DependencyProperty LeftProperty =
            DependencyProperty.RegisterAttached("Left", typeof(double), typeof(Canvas), new PropertyMetadata(0.0));
        public static readonly DependencyProperty TopProperty =
            DependencyProperty.RegisterAttached("Top", typeof(double), typeof(Canvas), new PropertyMetadata(0.0));
        public static void SetLeft(UIElement element, double length) => element.SetValue(LeftProperty, length);
        public static double GetLeft(UIElement element) => (double)(element.GetValue(LeftProperty) ?? 0.0);
        public static void SetTop(UIElement element, double length) => element.SetValue(TopProperty, length);
        public static double GetTop(UIElement element) => (double)(element.GetValue(TopProperty) ?? 0.0);
    }

    public class Border : FrameworkElement
    {
        public UIElement? Child { get; set; }
        public Brush? Background { get; set; }
        public Brush? BorderBrush { get; set; }
        public Thickness BorderThickness { get; set; }
        public Thickness Padding { get; set; }
        public CornerRadius CornerRadius { get; set; }

        public override Wkx.UiShim.UiControl BuildVirtualControl()
        {
            var p = new Wkx.UiShim.UiPanel { Visible = IsVisible, Enabled = IsEnabled };
            if (Child is not null) p.Children.Add(Child.BuildVirtualControl());
            return p;
        }
    }

    public class ScrollViewer : ContentControl
    {
        public ScrollBarVisibility VerticalScrollBarVisibility { get; set; } = ScrollBarVisibility.Auto;
        public ScrollBarVisibility HorizontalScrollBarVisibility { get; set; } = ScrollBarVisibility.Disabled;
        public double ViewportWidth => !double.IsNaN(ActualWidth) && ActualWidth > 0 ? ActualWidth : 800.0;
        public double ViewportHeight => !double.IsNaN(ActualHeight) && ActualHeight > 0 ? ActualHeight : 600.0;
        public double ExtentWidth => ViewportWidth;
        public double ExtentHeight => ViewportHeight;
        public double ScrollableWidth => Math.Max(0, ExtentWidth - ViewportWidth);
        public double ScrollableHeight => Math.Max(0, ExtentHeight - ViewportHeight);
        public double HorizontalOffset { get; private set; }
        public double VerticalOffset { get; private set; }
        public Visibility ComputedHorizontalScrollBarVisibility => HorizontalScrollBarVisibility == ScrollBarVisibility.Visible ? Visibility.Visible : Visibility.Collapsed;
        public Visibility ComputedVerticalScrollBarVisibility => VerticalScrollBarVisibility == ScrollBarVisibility.Visible ? Visibility.Visible : Visibility.Collapsed;
        public void ScrollToHorizontalOffset(double offset) => HorizontalOffset = offset;
        public void ScrollToVerticalOffset(double offset) => VerticalOffset = offset;
        public void ScrollToTop() => VerticalOffset = 0;
        public void ScrollToBottom() => VerticalOffset = ScrollableHeight;
        public void ScrollToHome() { HorizontalOffset = 0; VerticalOffset = 0; }
        public void ScrollToEnd() { VerticalOffset = ScrollableHeight; }
        public void ScrollToLeftEnd() => HorizontalOffset = 0;
        public void ScrollToRightEnd() => HorizontalOffset = ScrollableWidth;
    }

    public class GroupBox : HeaderedContentControl
    {
        public override Wkx.UiShim.UiControl BuildVirtualControl()
        {
            var g = new Wkx.UiShim.UiGroup
            {
                Text = Header?.ToString(),
                Visible = IsVisible,
                Enabled = IsEnabled,
            };
            if (Content is UIElement el) g.Children.Add(el.BuildVirtualControl());
            else if (Content is not null) g.Children.Add(new Wkx.UiShim.UiLabel { Text = Content.ToString() });
            return g;
        }
    }

    public class Expander : HeaderedContentControl
    {
        public bool IsExpanded { get; set; } = true;
    }

    public class TabItem : HeaderedContentControl;

    public class TabControl : Selector
    {
        public override Wkx.UiShim.UiControl BuildVirtualControl()
        {
            var tabs = new Wkx.UiShim.UiTabs
            {
                SelectedIndex = Math.Max(0, SelectedIndex),
                Visible = IsVisible,
                Enabled = IsEnabled,
                OnTabChanged = idx =>
                {
                    SelectedIndex = idx;
                    return Task.CompletedTask;
                },
            };
            foreach (var item in Items)
            {
                if (item is TabItem ti)
                {
                    var page = new Wkx.UiShim.UiPanel { Text = ti.Header?.ToString() ?? "Tab" };
                    page.Children.Add(ti.BuildVirtualControl());
                    tabs.Children.Add(page);
                }
            }
            return tabs;
        }
    }

    public class TextBlock : FrameworkElement
    {
        public static readonly DependencyProperty TextProperty =
            DependencyProperty.Register(nameof(Text), typeof(string), typeof(TextBlock), new PropertyMetadata(string.Empty));
        public string Text { get => (string)(GetValue(TextProperty) ?? string.Empty); set => SetValue(TextProperty, value); }
        public Brush? Background { get; set; }
        public Brush? Foreground { get; set; }
        public Thickness Padding { get; set; }
        public FontWeight FontWeight { get; set; } = FontWeights.Normal;
        public TextWrapping TextWrapping { get; set; }
        public TextAlignment TextAlignment { get; set; }
        public double FontSize { get; set; } = 12.0;

        public override Wkx.UiShim.UiControl BuildVirtualControl()
            => new Wkx.UiShim.UiLabel { Text = Text, Visible = IsVisible, Enabled = IsEnabled };
    }

    public class Label : ContentControl;

    public class TextBox : Primitives.TextBoxBase
    {
        public static readonly DependencyProperty TextProperty =
            DependencyProperty.Register(nameof(Text), typeof(string), typeof(TextBox), new PropertyMetadata(string.Empty));
        public string Text
        {
            get => (string)(GetValue(TextProperty) ?? string.Empty);
            set
            {
                SetValue(TextProperty, value);
                RaiseTextChanged();
            }
        }
        public int MaxLength { get; set; }
        public TextWrapping TextWrapping { get; set; }
        public int CaretIndex { get; set; }
        public int SelectionStart { get; set; }
        public int SelectionLength { get; set; }
        public string SelectedText { get; set; } = string.Empty;
        public int LineCount => string.IsNullOrEmpty(Text) ? 0 : Text.Split('\n').Length;

        public Rect GetRectFromCharacterIndex(int charIndex) => new(0, 0, 0, 0);
        public Rect GetRectFromCharacterIndex(int charIndex, bool trailingEdge) => new(0, 0, 0, 0);
        public int GetLineIndexFromCharacterIndex(int charIndex) => 0;
        public int GetCharacterIndexFromLineIndex(int lineIndex) => 0;
        public int GetLineLength(int lineIndex) => lineIndex == 0 ? Text.Length : 0;
        public string GetLineText(int lineIndex) => lineIndex == 0 ? Text : string.Empty;
        public void ScrollToLine(int lineIndex) { }

        public override Wkx.UiShim.UiControl BuildVirtualControl()
            => new Wkx.UiShim.UiTextBox
            {
                Value = Text,
                Visible = IsVisible,
                Enabled = IsEnabled && !IsReadOnly,
                OnValueChanged = val =>
                {
                    Text = val;
                    return Task.CompletedTask;
                },
            };
    }

    public class PasswordBox : Control
    {
        public string Password { get; set; } = string.Empty;
    }

    public class RichTextBox : Control;

    public class Button : ButtonBase
    {
        public bool IsDefault { get; set; }
        public bool IsCancel { get; set; }

        public override Wkx.UiShim.UiControl BuildVirtualControl()
            => new Wkx.UiShim.UiButton
            {
                Text = Content?.ToString() ?? "Button",
                Visible = IsVisible,
                Enabled = IsEnabled && (Command?.CanExecute(CommandParameter) ?? true),
                OnClick = () =>
                {
                    RaiseClick();
                    return Task.CompletedTask;
                },
            };
    }

    public class CheckBox : ToggleButton
    {
        public override Wkx.UiShim.UiControl BuildVirtualControl()
            => new Wkx.UiShim.UiCheckBox
            {
                Text = Content?.ToString(),
                Checked = IsChecked == true,
                Visible = IsVisible,
                Enabled = IsEnabled,
                OnCheckedChanged = val =>
                {
                    IsChecked = val;
                    return Task.CompletedTask;
                },
            };
    }

    public class RadioButton : ToggleButton
    {
        public string? GroupName { get; set; }
    }

    public class ComboBoxItem : ContentControl;

    public class ComboBox : Selector
    {
        public bool IsEditable { get; set; }
        public string Text { get; set; } = string.Empty;

        public override Wkx.UiShim.UiControl BuildVirtualControl()
        {
            var cmb = new Wkx.UiShim.UiComboBox
            {
                Visible = IsVisible,
                Enabled = IsEnabled,
                Value = SelectedItem?.ToString() ?? Text,
            };
            foreach (var item in ItemsSource ?? Items)
            {
                var label = item?.ToString();
                if (label is not null) cmb.Options.Add(label);
            }
            cmb.OnSelectionChanged = val =>
            {
                Text = val;
                SelectedIndex = cmb.Options.IndexOf(val);
                return Task.CompletedTask;
            };
            return cmb;
        }
    }

    public class ListBoxItem : ContentControl;

    public class ListBox : Selector
    {
        public SelectionMode SelectionMode { get; set; } = SelectionMode.Single;
    }

    public abstract class ViewBase : DependencyObject;

    public class GridViewColumn : DependencyObject
    {
        public object? Header { get; set; }
        public double Width { get; set; } = double.NaN;
        public Data.BindingBase? DisplayMemberBinding { get; set; }
    }

    public class GridViewColumnCollection : ObservableCollection<GridViewColumn>;

    public class GridView : ViewBase
    {
        public GridViewColumnCollection Columns { get; } = [];
    }

    public class ListView : Selector
    {
        public static readonly DependencyProperty ViewProperty =
            DependencyProperty.Register(nameof(View), typeof(ViewBase), typeof(ListView));

        public ViewBase? View
        {
            get => GetValue(ViewProperty) as ViewBase;
            set => SetValue(ViewProperty, value);
        }

        public SelectionMode SelectionMode { get; set; } = SelectionMode.Single;
    }

    public class TreeViewItem : HeaderedContentControl
    {
        public ItemCollection Items { get; } = [];
        public bool IsExpanded { get; set; }
        public bool IsSelected { get; set; }
    }

    public class TreeView : ItemsControl
    {
        public object? SelectedItem { get; set; }
        public event RoutedPropertyChangedEventHandler<object>? SelectedItemChanged;
        internal bool HasSelectedItemChangedHandlers => SelectedItemChanged is not null;
        internal void InvokeSelectedItemChanged(object? oldItem, object? newItem)
        {
            SelectedItem = newItem;
            SelectedItemChanged?.Invoke(this, new RoutedPropertyChangedEventArgs<object>(oldItem!, newItem!));
        }
    }

    public abstract class DataGridColumn : DependencyObject
    {
        public object? Header { get; set; }
        public bool IsReadOnly { get; set; }
        public Visibility Visibility { get; set; } = Visibility.Visible;
        public double Width { get; set; } = double.NaN;
    }

    public abstract class DataGridBoundColumn : DataGridColumn
    {
        public Data.BindingBase? Binding { get; set; }
    }

    public class DataGridTextColumn : DataGridBoundColumn;
    public class DataGridCheckBoxColumn : DataGridBoundColumn;
    public class DataGridComboBoxColumn : DataGridColumn
    {
        public Data.BindingBase? SelectedItemBinding { get; set; }
        public IEnumerable? ItemsSource { get; set; }
    }
    public class DataGridTemplateColumn : DataGridColumn
    {
        public DataTemplate? CellTemplate { get; set; }
        public DataTemplate? CellEditingTemplate { get; set; }
    }

    public enum DataGridEditAction { Cancel = 0, Commit = 1 }

    public class DataGridRow : ContentControl
    {
        public object? Item { get; set; }
        public int GetIndex() => 0;
    }

    public class DataGridBeginningEditEventArgs(DataGridColumn column, DataGridRow row, RoutedEventArgs? editingEventArgs = null) : EventArgs
    {
        public DataGridColumn Column { get; } = column;
        public DataGridRow Row { get; } = row;
        public RoutedEventArgs? EditingEventArgs { get; } = editingEventArgs;
        public bool Cancel { get; set; }
    }

    public class DataGridCellEditEndingEventArgs(DataGridColumn column, DataGridRow row, FrameworkElement editingElement, DataGridEditAction editAction) : EventArgs
    {
        public DataGridColumn Column { get; } = column;
        public DataGridRow Row { get; } = row;
        public FrameworkElement EditingElement { get; } = editingElement;
        public DataGridEditAction EditAction { get; } = editAction;
        public bool Cancel { get; set; }
    }

    public class DataGridRowEditEndingEventArgs(DataGridRow row, DataGridEditAction editAction) : EventArgs
    {
        public DataGridRow Row { get; } = row;
        public DataGridEditAction EditAction { get; } = editAction;
        public bool Cancel { get; set; }
    }

    public class DataGrid : Selector
    {
        public List<DataGridColumn> Columns { get; } = [];
        public bool AutoGenerateColumns { get; set; } = true;
        public bool CanUserAddRows { get; set; } = true;
        public bool CanUserDeleteRows { get; set; } = true;
        public bool IsReadOnly { get; set; }
        public DataGridSelectionMode SelectionMode { get; set; } = DataGridSelectionMode.Extended;

        public event EventHandler<DataGridBeginningEditEventArgs>? BeginningEdit;
        public event EventHandler<DataGridCellEditEndingEventArgs>? CellEditEnding;
        public event EventHandler<DataGridRowEditEndingEventArgs>? RowEditEnding;

        internal void RaiseBeginningEdit(DataGridBeginningEditEventArgs e) => BeginningEdit?.Invoke(this, e);
        internal void RaiseCellEditEnding(DataGridCellEditEndingEventArgs e) => CellEditEnding?.Invoke(this, e);
        internal void RaiseRowEditEnding(DataGridRowEditEndingEventArgs e) => RowEditEnding?.Invoke(this, e);

        public override Wkx.UiShim.UiControl BuildVirtualControl()
        {
            var dg = new Wkx.UiShim.UiDataGrid
            {
                SelectedIndex = SelectedIndex >= 0 ? SelectedIndex : null,
                Visible = IsVisible,
                Enabled = IsEnabled,
                OnRowSelected = idx =>
                {
                    SelectedIndex = idx;
                    return Task.CompletedTask;
                },
            };
            foreach (var col in Columns)
            {
                dg.Columns.Add(col.Header?.ToString() ?? string.Empty);
            }
            return dg;
        }
    }

    public class ProgressBar : RangeBase
    {
        public static readonly DependencyProperty IsIndeterminateProperty =
            DependencyProperty.Register(nameof(IsIndeterminate), typeof(bool), typeof(ProgressBar), new PropertyMetadata(false));

        public bool IsIndeterminate
        {
            get => (bool)(GetValue(IsIndeterminateProperty) ?? false);
            set => SetValue(IsIndeterminateProperty, value);
        }

        public override Wkx.UiShim.UiControl BuildVirtualControl()
        {
            var span = Math.Max(1.0, Maximum - Minimum);
            var pct = (int)Math.Round(((Value - Minimum) / span) * 100.0);
            return new Wkx.UiShim.UiProgressBar
            {
                Progress = pct,
                Indeterminate = IsIndeterminate,
                Visible = IsVisible,
                Enabled = IsEnabled,
            };
        }
    }

    public class Slider : RangeBase;

    public class Separator : Control
    {
        public override Wkx.UiShim.UiControl BuildVirtualControl() => new Wkx.UiShim.UiDivider { Visible = IsVisible };
    }

    public class Image : FrameworkElement
    {
        public ImageSource? Source { get; set; }
        public Stretch Stretch { get; set; } = Stretch.Uniform;
    }

    public class Menu : ItemsControl;
    public sealed class ContextMenuEventArgs : RoutedEventArgs
    {
        public double CursorLeft { get; init; }
        public double CursorTop { get; init; }
    }
    public delegate void ContextMenuEventHandler(object sender, ContextMenuEventArgs e);

    public class ContextMenu : ItemsControl
    {
        public bool IsOpen { get; set; }
    }
    public class MenuItem : HeaderedContentControl
    {
        public ItemCollection Items { get; } = [];
        public ICommand? Command { get; set; }
        public object? CommandParameter { get; set; }
        public bool IsCheckable { get; set; }
        public bool IsChecked { get; set; }
        public event RoutedEventHandler? Click;
        internal bool HasClickHandlers => Click is not null;
        internal void RaiseClick() => Click?.Invoke(this, new RoutedEventArgs());
    }
    public class ToolBar : ItemsControl;
    public class StatusBar : ItemsControl;
    public class StatusBarItem : ContentControl;

    public class ToolTip : ContentControl
    {
        public bool IsOpen { get; set; }
        public bool StaysOpen { get; set; } = true;
        public bool HasDropShadow { get; set; } = true;
        public double HorizontalOffset { get; set; }
        public double VerticalOffset { get; set; }
        public UIElement? PlacementTarget { get; set; }
        public Primitives.PlacementMode Placement { get; set; }
    }

    public static class ToolTipService
    {
        public static readonly DependencyProperty ToolTipProperty =
            DependencyProperty.RegisterAttached("ToolTip", typeof(object), typeof(ToolTipService));
        public static readonly DependencyProperty IsEnabledProperty =
            DependencyProperty.RegisterAttached("IsEnabled", typeof(bool), typeof(ToolTipService), new PropertyMetadata(true));
        public static readonly DependencyProperty InitialShowDelayProperty =
            DependencyProperty.RegisterAttached("InitialShowDelay", typeof(int), typeof(ToolTipService), new PropertyMetadata(400));
        public static readonly DependencyProperty ShowDurationProperty =
            DependencyProperty.RegisterAttached("ShowDuration", typeof(int), typeof(ToolTipService), new PropertyMetadata(5000));

        public static object? GetToolTip(DependencyObject element) => element.GetValue(ToolTipProperty);
        public static void SetToolTip(DependencyObject element, object? value) => element.SetValue(ToolTipProperty, value);
        public static bool GetIsEnabled(DependencyObject element) => (bool)(element.GetValue(IsEnabledProperty) ?? true);
        public static void SetIsEnabled(DependencyObject element, bool value) => element.SetValue(IsEnabledProperty, value);
        public static int GetInitialShowDelay(DependencyObject element) => (int)(element.GetValue(InitialShowDelayProperty) ?? 400);
        public static void SetInitialShowDelay(DependencyObject element, int value) => element.SetValue(InitialShowDelayProperty, value);
        public static int GetShowDuration(DependencyObject element) => (int)(element.GetValue(ShowDurationProperty) ?? 5000);
        public static void SetShowDuration(DependencyObject element, int value) => element.SetValue(ShowDurationProperty, value);
    }
}

namespace System.Windows.Controls.Primitives
{
    public enum PlacementMode
    {
        Absolute = 0,
        Relative = 1,
        Bottom = 2,
        Center = 3,
        Right = 4,
        AbsolutePoint = 5,
        RelativePoint = 6,
        Mouse = 7,
        MousePoint = 8,
        Left = 9,
        Top = 10,
        Custom = 11,
    }
    public abstract class ButtonBase : ContentControl
    {
        public ICommand? Command { get; set; }
        public object? CommandParameter { get; set; }
        public event RoutedEventHandler? Click;
        internal bool HasClickHandlers => Click is not null;
        internal void InvokeClick() => RaiseClick();

        protected void RaiseClick()
        {
            Click?.Invoke(this, new RoutedEventArgs());
            if (Command?.CanExecute(CommandParameter) == true)
            {
                Command.Execute(CommandParameter);
            }
        }
    }

    public class ToggleButton : ButtonBase
    {
        public static readonly DependencyProperty IsCheckedProperty =
            DependencyProperty.Register(nameof(IsChecked), typeof(bool?), typeof(ToggleButton), new PropertyMetadata(false));

        public bool? IsChecked
        {
            get => (bool?)GetValue(IsCheckedProperty);
            set
            {
                SetValue(IsCheckedProperty, value);
                if (value == true) Checked?.Invoke(this, new RoutedEventArgs());
                else if (value == false) Unchecked?.Invoke(this, new RoutedEventArgs());
            }
        }

        public bool IsThreeState { get; set; }
        public event RoutedEventHandler? Checked;
        public event RoutedEventHandler? Unchecked;
    }

    public abstract class Selector : ItemsControl
    {
        public static readonly DependencyProperty SelectedIndexProperty =
            DependencyProperty.Register(nameof(SelectedIndex), typeof(int), typeof(Selector), new PropertyMetadata(-1));
        public static readonly DependencyProperty SelectedItemProperty =
            DependencyProperty.Register(nameof(SelectedItem), typeof(object), typeof(Selector));
        public static readonly DependencyProperty SelectedValueProperty =
            DependencyProperty.Register(nameof(SelectedValue), typeof(object), typeof(Selector));

        public int SelectedIndex
        {
            get => (int)(GetValue(SelectedIndexProperty) ?? -1);
            set => SetValue(SelectedIndexProperty, value);
        }

        public object? SelectedItem
        {
            get => GetValue(SelectedItemProperty);
            set => SetValue(SelectedItemProperty, value);
        }

        public object? SelectedValue
        {
            get => GetValue(SelectedValueProperty);
            set => SetValue(SelectedValueProperty, value);
        }

        public string? SelectedValuePath { get; set; }
        public event SelectionChangedEventHandler? SelectionChanged;
        internal bool HasSelectionChangedHandlers => SelectionChanged is not null;
        internal void RaiseSelectionChanged(SelectionChangedEventArgs args) => SelectionChanged?.Invoke(this, args);
        internal void InvokeSelectionChanged(object? oldItem, object? newItem)
        {
            var removed = oldItem is null ? new ArrayList() : new ArrayList { oldItem };
            var added = newItem is null ? new ArrayList() : new ArrayList { newItem };
            RaiseSelectionChanged(new SelectionChangedEventArgs(removed, added));
        }
    }

    public abstract class RangeBase : Control
    {
        public double Minimum { get; set; }
        public double Maximum { get; set; } = 100.0;
        public double Value { get; set; }
        public double SmallChange { get; set; } = 1.0;
        public double LargeChange { get; set; } = 10.0;
    }

    public class Popup : FrameworkElement
    {
        public UIElement? Child { get; set; }
        public bool IsOpen { get; set; }
        public UIElement? PlacementTarget { get; set; }
    }

    public class Thumb : Control;

    public abstract class TextBoxBase : Control
    {
        public static readonly DependencyProperty IsReadOnlyProperty =
            DependencyProperty.Register(nameof(IsReadOnly), typeof(bool), typeof(TextBoxBase), new PropertyMetadata(false));

        public bool IsReadOnly
        {
            get => (bool)(GetValue(IsReadOnlyProperty) ?? false);
            set => SetValue(IsReadOnlyProperty, value);
        }

        public bool IsReadOnlyCaretVisible { get; set; }
        public bool AcceptsReturn { get; set; }
        public bool AcceptsTab { get; set; }
        public bool AutoWordSelection { get; set; }
        public Brush? CaretBrush { get; set; }
        public Brush? SelectionBrush { get; set; }
        public double VerticalOffset { get; set; }
        public double HorizontalOffset { get; set; }

        public event TextChangedEventHandler? TextChanged;
        internal bool HasTextChangedHandlers => TextChanged is not null;

        protected void RaiseTextChanged() => TextChanged?.Invoke(this, new TextChangedEventArgs());

        public void AppendText(string textData)
        {
            if (this is TextBox tb) tb.Text += textData ?? string.Empty;
        }

        public void Clear()
        {
            if (this is TextBox tb) tb.Text = string.Empty;
        }

        public void SelectAll() { }
        public void ScrollToHome() { }
        public void ScrollToEnd() { }
        public void ScrollToVerticalOffset(double offset) => VerticalOffset = offset;
        public void ScrollToHorizontalOffset(double offset) => HorizontalOffset = offset;
        public void Copy() { }
        public void Cut() { }
        public void Paste() { }
    }
}
