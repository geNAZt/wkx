namespace Wkx.UiShim.WinForms;

/// <summary>Clean-room WinForms-shaped base control backed by <see cref="UiControl"/>.</summary>
public class Control
{
    private readonly UiControl _node;
    protected Control(UiControl? node = null) => _node = node ?? new UiPanel();
    internal UiControl Node => _node;
    public string? Text { get => _node.Text; set => _node.Text = value; }
    public bool Enabled { get => _node.Enabled; set => _node.Enabled = value; }
    public bool Visible { get => _node.Visible; set => _node.Visible = value; }
    public void AddControl(Control child) => _node.Children.Add(child.Node);
    public UiControl AsVirtualControl() => _node;
}

public class UserControl : Control
{
    public UserControl() : base(new UiPanel()) { }
}

public sealed class Panel : Control
{
    public Panel() : base(new UiStack()) { }
}

public sealed class Label : Control
{
    public Label() : base(new UiLabel()) { }
}

public sealed class Button : Control
{
    private readonly UiButton _btn;
    public Button() : this(new UiButton()) { }
    private Button(UiButton btn) : base(btn) => _btn = btn;
    public event Func<Task>? Click { add => _btn.OnClick += value; remove => _btn.OnClick -= value; }
}

public sealed class TextBox : Control
{
    private readonly UiTextBox _box;
    public TextBox() : this(new UiTextBox()) { }
    private TextBox(UiTextBox box) : base(box) => _box = box;
    public new string Text { get => _box.Value; set => _box.Value = value; }
}

public sealed class CheckBox : Control
{
    private readonly UiCheckBox _chk;
    public CheckBox() : this(new UiCheckBox()) { }
    private CheckBox(UiCheckBox chk) : base(chk) => _chk = chk;
    public bool Checked { get => _chk.Checked; set => _chk.Checked = value; }
}

public sealed class ComboBox : Control
{
    private readonly UiComboBox _cmb;
    public ComboBox() : this(new UiComboBox()) { }
    private ComboBox(UiComboBox cmb) : base(cmb) => _cmb = cmb;
    public List<string> Items => _cmb.Options;
}

public sealed class TabControl : Control
{
    private readonly UiTabs _tabs;
    public TabControl() : this(new UiTabs()) { }
    private TabControl(UiTabs tabs) : base(tabs) => _tabs = tabs;
    public void AddTabPage(string title, Control body)
    {
        var page = new UiPanel { Text = title };
        page.Children.Add(body.Node);
        _tabs.Children.Add(page);
    }
}

public sealed class DataGridView : Control
{
    private readonly UiDataGrid _grid;
    public DataGridView() : this(new UiDataGrid()) { }
    private DataGridView(UiDataGrid grid) : base(grid) => _grid = grid;
    public List<string> Columns => _grid.Columns;
    public List<List<string>> Rows => _grid.Rows;
}
