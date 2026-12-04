namespace Wkx.UiShim.Wpf;

/// <summary>Clean-room WPF-shaped base UI element backed by <see cref="UiControl"/>.</summary>
public abstract class UIElement
{
    internal abstract UiControl Node { get; }
    public bool IsEnabled { get => Node.Enabled; set => Node.Enabled = value; }
    public bool IsVisible { get => Node.Visible; set => Node.Visible = value; }
    public UiControl AsVirtualControl() => Node;
}

public abstract class FrameworkElement : UIElement
{
    public object? DataContext { get; set; }
}

public class UserControl : FrameworkElement
{
    private readonly UiPanel _panel = new();
    internal override UiControl Node => _panel;
    public UIElement? Content
    {
        get => null;
        set
        {
            _panel.Children.Clear();
            if (value is not null) _panel.Children.Add(value.Node);
        }
    }
}

public sealed class StackPanel : FrameworkElement
{
    private readonly UiStack _stack = new();
    internal override UiControl Node => _stack;
    public List<UIElement> Children { get; } = [];
    public void AddChild(UIElement child)
    {
        Children.Add(child);
        _stack.Children.Add(child.Node);
    }
}

public sealed class Grid : FrameworkElement
{
    private readonly UiGrid _grid = new();
    internal override UiControl Node => _grid;
    public List<UIElement> Children { get; } = [];
    public void AddChild(UIElement child)
    {
        Children.Add(child);
        _grid.Children.Add(child.Node);
    }
}

public sealed class TextBlock : FrameworkElement
{
    private readonly UiLabel _label = new();
    internal override UiControl Node => _label;
    public string? Text { get => _label.Text; set => _label.Text = value; }
}

public sealed class Button : FrameworkElement
{
    private readonly UiButton _btn = new();
    internal override UiControl Node => _btn;
    public string? Content { get => _btn.Text; set => _btn.Text = value; }
    public event Func<Task>? Click { add => _btn.OnClick += value; remove => _btn.OnClick -= value; }
}

public sealed class TextBox : FrameworkElement
{
    private readonly UiTextBox _box = new();
    internal override UiControl Node => _box;
    public string Text { get => _box.Value; set => _box.Value = value; }
    public event Func<string, Task>? TextChanged { add => _box.OnValueChanged += value; remove => _box.OnValueChanged -= value; }
}

public sealed class CheckBox : FrameworkElement
{
    private readonly UiCheckBox _chk = new();
    internal override UiControl Node => _chk;
    public string? Content { get => _chk.Text; set => _chk.Text = value; }
    public bool IsChecked { get => _chk.Checked; set => _chk.Checked = value; }
}

public sealed class ComboBox : FrameworkElement
{
    private readonly UiComboBox _cmb = new();
    internal override UiControl Node => _cmb;
    public List<string> Items => _cmb.Options;
    public string SelectedItem { get => _cmb.Value; set => _cmb.Value = value; }
}

public sealed class TabControl : FrameworkElement
{
    private readonly UiTabs _tabs = new();
    internal override UiControl Node => _tabs;
    public void AddTab(string header, UIElement content)
    {
        var tab = new UiPanel { Text = header };
        tab.Children.Add(content.Node);
        _tabs.Children.Add(tab);
    }
}

public sealed class DataGrid : FrameworkElement
{
    private readonly UiDataGrid _grid = new();
    internal override UiControl Node => _grid;
    public List<string> Columns => _grid.Columns;
    public List<List<string>> Rows => _grid.Rows;
}
