using System.ComponentModel;
using System.Reflection;

namespace System.Windows.Forms;

public interface IWin32Window
{
    IntPtr Handle { get; }
}

public enum DialogResult
{
    None = 0,
    OK = 1,
    Cancel = 2,
    Abort = 3,
    Retry = 4,
    Ignore = 5,
    Yes = 6,
    No = 7,
}

public enum MessageBoxButtons
{
    OK = 0,
    OKCancel = 1,
    AbortRetryIgnore = 2,
    YesNoCancel = 3,
    YesNo = 4,
    RetryCancel = 5,
}

public enum MessageBoxIcon
{
    None = 0,
    Hand = 16,
    Stop = 16,
    Error = 16,
    Question = 32,
    Exclamation = 48,
    Warning = 48,
    Asterisk = 64,
    Information = 64,
}

public enum MessageBoxDefaultButton
{
    Button1 = 0,
    Button2 = 256,
    Button3 = 512,
}

[Flags]
public enum MessageBoxOptions
{
    DefaultDesktopOnly = 0x20000,
    RightAlign = 0x80000,
    RtlReading = 0x100000,
    ServiceNotification = 0x200000,
}

[Flags]
public enum Keys
{
    Modifiers = -65536,
    None = 0,
    LButton = 1,
    RButton = 2,
    Cancel = 3,
    MButton = 4,
    Back = 8,
    Tab = 9,
    LineFeed = 10,
    Clear = 12,
    Return = 13,
    Enter = 13,
    ShiftKey = 16,
    ControlKey = 17,
    Menu = 18,
    Pause = 19,
    Capital = 20,
    CapsLock = 20,
    Escape = 27,
    Space = 32,
    PageUp = 33,
    PageDown = 34,
    End = 35,
    Home = 36,
    Left = 37,
    Up = 38,
    Right = 39,
    Down = 40,
    Insert = 45,
    Delete = 46,
    D0 = 48,
    D1 = 49,
    D2 = 50,
    D3 = 51,
    D4 = 52,
    D5 = 53,
    D6 = 54,
    D7 = 55,
    D8 = 56,
    D9 = 57,
    A = 65,
    B = 66,
    C = 67,
    D = 68,
    E = 69,
    F = 70,
    G = 71,
    H = 72,
    I = 73,
    J = 74,
    K = 75,
    L = 76,
    M = 77,
    N = 78,
    O = 79,
    P = 80,
    Q = 81,
    R = 82,
    S = 83,
    T = 84,
    U = 85,
    V = 86,
    W = 87,
    X = 88,
    Y = 89,
    Z = 90,
    F1 = 112,
    F2 = 113,
    F3 = 114,
    F4 = 115,
    F5 = 116,
    F6 = 117,
    F7 = 118,
    F8 = 119,
    F9 = 120,
    F10 = 121,
    F11 = 122,
    F12 = 123,
    KeyCode = 65535,
    Shift = 65536,
    Control = 131072,
    Alt = 262144,
}

public enum DockStyle
{
    None = 0,
    Top = 1,
    Bottom = 2,
    Left = 3,
    Right = 4,
    Fill = 5,
}

public enum FormStartPosition
{
    Manual = 0,
    CenterScreen = 1,
    WindowsDefaultLocation = 2,
    WindowsDefaultBounds = 3,
    CenterParent = 4,
}

public enum FormBorderStyle
{
    None = 0,
    FixedSingle = 1,
    Fixed3D = 2,
    FixedDialog = 3,
    Sizable = 4,
    FixedToolWindow = 5,
    SizableToolWindow = 6,
}

[Flags]
public enum AnchorStyles
{
    None = 0,
    Top = 1,
    Bottom = 2,
    Left = 4,
    Right = 8,
}

public enum CheckState
{
    Unchecked = 0,
    Checked = 1,
    Indeterminate = 2,
}

public enum AutoScaleMode
{
    None = 0,
    Font = 1,
    Dpi = 2,
    Inherit = 3,
}

public static class MessageBox
{
    public static Func<string, string, MessageBoxButtons, MessageBoxIcon, DialogResult>? Handler { get; set; }

    public static DialogResult Show(string text)
        => Show(null, text, string.Empty, MessageBoxButtons.OK, MessageBoxIcon.None);

    public static DialogResult Show(string text, string caption)
        => Show(null, text, caption, MessageBoxButtons.OK, MessageBoxIcon.None);

    public static DialogResult Show(string text, string caption, MessageBoxButtons buttons)
        => Show(null, text, caption, buttons, MessageBoxIcon.None);

    public static DialogResult Show(string text, string caption, MessageBoxButtons buttons, MessageBoxIcon icon)
        => Show(null, text, caption, buttons, icon);

    public static DialogResult Show(string text, string caption, MessageBoxButtons buttons, MessageBoxIcon icon, MessageBoxDefaultButton defaultButton)
        => Show(null, text, caption, buttons, icon, defaultButton);

    public static DialogResult Show(string text, string caption, MessageBoxButtons buttons, MessageBoxIcon icon, MessageBoxDefaultButton defaultButton, MessageBoxOptions options)
        => Show(null, text, caption, buttons, icon, defaultButton, options);

    public static DialogResult Show(IWin32Window? owner, string text)
        => Show(owner, text, string.Empty, MessageBoxButtons.OK, MessageBoxIcon.None);

    public static DialogResult Show(IWin32Window? owner, string text, string caption)
        => Show(owner, text, caption, MessageBoxButtons.OK, MessageBoxIcon.None);

    public static DialogResult Show(IWin32Window? owner, string text, string caption, MessageBoxButtons buttons)
        => Show(owner, text, caption, buttons, MessageBoxIcon.None);

    public static DialogResult Show(IWin32Window? owner, string text, string caption, MessageBoxButtons buttons, MessageBoxIcon icon)
        => Show(owner, text, caption, buttons, icon, MessageBoxDefaultButton.Button1, 0);

    public static DialogResult Show(IWin32Window? owner, string text, string caption, MessageBoxButtons buttons, MessageBoxIcon icon, MessageBoxDefaultButton defaultButton)
        => Show(owner, text, caption, buttons, icon, defaultButton, 0);

    public static DialogResult Show(IWin32Window? owner, string text, string caption, MessageBoxButtons buttons, MessageBoxIcon icon, MessageBoxDefaultButton defaultButton, MessageBoxOptions options)
    {
        _ = owner;
        _ = defaultButton;
        _ = options;
        if (Handler is { } handler)
        {
            return handler(text ?? string.Empty, caption ?? string.Empty, buttons, icon);
        }
        return buttons is MessageBoxButtons.YesNo or MessageBoxButtons.YesNoCancel
            ? DialogResult.Yes
            : DialogResult.OK;
    }
}

public abstract class CommonDialog : IDisposable
{
    public static Func<CommonDialog, DialogResult>? ShowDialogHandler { get; set; }

    public object? Tag { get; set; }

    public DialogResult ShowDialog() => ShowDialog(null);

    public DialogResult ShowDialog(IWin32Window? owner)
    {
        _ = owner;
        if (ShowDialogHandler is { } handler)
        {
            return handler(this);
        }
        return DialogResult.Cancel;
    }

    public abstract void Reset();

    public void Dispose()
    {
        Dispose(true);
        GC.SuppressFinalize(this);
    }

    protected virtual void Dispose(bool disposing)
    {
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
    public virtual bool CheckFileExists { get; set; }
    public bool ValidateNames { get; set; } = true;
    public bool DereferenceLinks { get; set; } = true;
    public bool SupportMultiDottedExtensions { get; set; }
    public bool AutoUpgradeEnabled { get; set; } = true;

    public event CancelEventHandler? FileOk;

    protected void OnFileOk(CancelEventArgs e) => FileOk?.Invoke(this, e);

    public override void Reset()
    {
        Filter = string.Empty;
        FilterIndex = 1;
        FileName = string.Empty;
        FileNames = [];
        InitialDirectory = string.Empty;
        Title = string.Empty;
        DefaultExt = string.Empty;
        RestoreDirectory = false;
        AddExtension = true;
        CheckPathExists = true;
        CheckFileExists = false;
        ValidateNames = true;
        DereferenceLinks = true;
        SupportMultiDottedExtensions = false;
    }
}

public sealed class OpenFileDialog : FileDialog
{
    public OpenFileDialog()
    {
        CheckFileExists = true;
    }

    public bool Multiselect { get; set; }
    public bool ReadOnlyChecked { get; set; }
    public bool ShowReadOnly { get; set; }

    public string SafeFileName => Path.GetFileName(FileName) ?? string.Empty;

    public string[] SafeFileNames => Array.ConvertAll(FileNames, static f => Path.GetFileName(f) ?? string.Empty);

    public Stream OpenFile() => File.OpenRead(FileName);

    public override void Reset()
    {
        base.Reset();
        CheckFileExists = true;
        Multiselect = false;
        ReadOnlyChecked = false;
        ShowReadOnly = false;
    }
}

public sealed class SaveFileDialog : FileDialog
{
    public bool OverwritePrompt { get; set; } = true;
    public bool CreatePrompt { get; set; }

    public Stream OpenFile() => File.Create(FileName);

    public override void Reset()
    {
        base.Reset();
        OverwritePrompt = true;
        CreatePrompt = false;
    }
}

public sealed class FolderBrowserDialog : CommonDialog
{
    public string Description { get; set; } = string.Empty;
    public string SelectedPath { get; set; } = string.Empty;
    public bool ShowNewFolderButton { get; set; } = true;
    public Environment.SpecialFolder RootFolder { get; set; } = Environment.SpecialFolder.Desktop;

    public override void Reset()
    {
        Description = string.Empty;
        SelectedPath = string.Empty;
        ShowNewFolderButton = true;
        RootFolder = Environment.SpecialFolder.Desktop;
    }
}

public static class Application
{
    public static string StartupPath => AppContext.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar);
    public static string ExecutablePath => Environment.ProcessPath ?? Path.Combine(AppContext.BaseDirectory, "Wkx.DcaHost");
    public static string ProductName => Assembly.GetEntryAssembly()?.GetName().Name ?? "wkx";
    public static string ProductVersion => Assembly.GetEntryAssembly()?.GetName().Version?.ToString() ?? "1.0.0.0";
    public static string CompanyName => "wkx";

    public static void DoEvents() { }
    public static void EnableVisualStyles() { }
    public static void SetCompatibleTextRenderingDefault(bool defaultValue) { _ = defaultValue; }
    public static void Exit() { }
    public static void Exit(CancelEventArgs e) { _ = e; }
}

public static class Clipboard
{
    private static string _text = string.Empty;
    private static object? _data;

    public static void SetText(string text)
    {
        _text = text ?? string.Empty;
        _data = _text;
    }

    public static string GetText() => _text;

    public static bool ContainsText() => !string.IsNullOrEmpty(_text);

    public static void Clear()
    {
        _text = string.Empty;
        _data = null;
    }

    public static void SetDataObject(object? data)
    {
        _data = data;
        if (data is string s) _text = s;
    }

    public static void SetDataObject(object? data, bool copy)
    {
        _ = copy;
        SetDataObject(data);
    }

    public static object? GetDataObject() => _data;
}

public sealed class Cursor
{
    public static Cursor? Current { get; set; }
    public IntPtr Handle { get; }

    public Cursor() { }
    public Cursor(IntPtr handle) => Handle = handle;
}

public static class Cursors
{
    public static Cursor Default { get; } = new();
    public static Cursor WaitCursor { get; } = new();
    public static Cursor Hand { get; } = new();
    public static Cursor Arrow { get; } = new();
    public static Cursor IBeam { get; } = new();
    public static Cursor Cross { get; } = new();
}

public sealed class Screen
{
    public static Screen PrimaryScreen { get; } = new();
    public static Screen[] AllScreens { get; } = [PrimaryScreen];
}

public static class SendKeys
{
    public static void Send(string keys) { _ = keys; }
    public static void SendWait(string keys) { _ = keys; }
}

public enum HelpNavigator
{
    Topic = unchecked((int)0x80000001),
    TableOfContents = unchecked((int)0x80000002),
    Index = unchecked((int)0x80000003),
    Find = unchecked((int)0x80000004),
    AssociateIndex = unchecked((int)0x80000005),
    KeywordIndex = unchecked((int)0x80000006),
    TopicId = unchecked((int)0x80000007),
}

public static class Help
{
    public static void ShowHelp(Control? parent, string url)
    {
        _ = parent;
        _ = url;
    }

    public static void ShowHelp(Control? parent, string url, HelpNavigator navigator)
    {
        _ = parent;
        _ = url;
        _ = navigator;
    }

    public static void ShowHelp(Control? parent, string url, string keyword)
    {
        _ = parent;
        _ = url;
        _ = keyword;
    }

    public static void ShowHelp(Control? parent, string url, HelpNavigator command, object? parameter)
    {
        _ = parent;
        _ = url;
        _ = command;
        _ = parameter;
    }

    public static void ShowHelpIndex(Control? parent, string url)
    {
        _ = parent;
        _ = url;
    }

    public static void ShowPopup(Control? parent, string caption, object? location)
    {
        _ = parent;
        _ = caption;
        _ = location;
    }
}

public class Timer : IDisposable
{
    public bool Enabled { get; set; }
    public int Interval { get; set; } = 100;
    public object? Tag { get; set; }

    public event EventHandler? Tick;

    public void Start() => Enabled = true;
    public void Stop() => Enabled = false;
    protected virtual void OnTick(EventArgs e) => Tick?.Invoke(this, e);

    public void Dispose()
    {
        Enabled = false;
        GC.SuppressFinalize(this);
    }
}

public class ToolTip : IDisposable
{
    public bool Active { get; set; } = true;
    public int AutoPopDelay { get; set; } = 5000;
    public int InitialDelay { get; set; } = 500;
    public int ReshowDelay { get; set; } = 100;
    public bool ShowAlways { get; set; }
    public string ToolTipTitle { get; set; } = string.Empty;

    private readonly Dictionary<Control, string> _tips = new();

    public void SetToolTip(Control control, string? caption)
    {
        if (caption is null) _tips.Remove(control);
        else _tips[control] = caption;
    }

    public string GetToolTip(Control control) => _tips.TryGetValue(control, out var tip) ? tip : string.Empty;
    public void RemoveAll() => _tips.Clear();
    public void Dispose() => GC.SuppressFinalize(this);
}

public class Control : IWin32Window, IDisposable
{
    private readonly List<Control> _controls = new();

    public IntPtr Handle => IntPtr.Zero;
    public string Name { get; set; } = string.Empty;
    public virtual string Text { get; set; } = string.Empty;
    public bool Enabled { get; set; } = true;
    public bool Visible { get; set; } = true;
    public DockStyle Dock { get; set; }
    public AnchorStyles Anchor { get; set; } = AnchorStyles.Top | AnchorStyles.Left;
    public int TabIndex { get; set; }
    public bool TabStop { get; set; } = true;
    public int Width { get; set; }
    public int Height { get; set; }
    public int Left { get; set; }
    public int Top { get; set; }
    public System.Drawing.Point Location { get; set; }
    public System.Drawing.Size Size { get; set; }
    public System.Drawing.Size ClientSize { get; set; }
    public System.Drawing.Size MinimumSize { get; set; }
    public System.Drawing.Size MaximumSize { get; set; }
    public virtual bool AutoSize { get; set; }
    public bool UseVisualStyleBackColor { get; set; }
    public object? Tag { get; set; }
    public Cursor? Cursor { get; set; }
    public Control? Parent { get; set; }
    public IList<Control> Controls => _controls;

    public event EventHandler? Click;
    public event EventHandler? TextChanged;

    public void Focus() { }
    public void Show() => Visible = true;
    public void Hide() => Visible = false;
    public void Invalidate() { }
    public void Refresh() { }
    public void SuspendLayout() { }
    public void ResumeLayout() { }
    public void ResumeLayout(bool performLayout) { _ = performLayout; }

    protected virtual void OnClick(EventArgs e) => Click?.Invoke(this, e);
    protected virtual void OnTextChanged(EventArgs e) => TextChanged?.Invoke(this, e);

    public void Dispose()
    {
        Dispose(true);
        GC.SuppressFinalize(this);
    }

    protected virtual void Dispose(bool disposing)
    {
    }
}

public class ContainerControl : Control
{
    public AutoScaleMode AutoScaleMode { get; set; } = AutoScaleMode.Font;
    public System.Drawing.SizeF AutoScaleDimensions { get; set; }
    public Control? ActiveControl { get; set; }
    public void PerformAutoScale() { }
}

public class UserControl : ContainerControl
{
}

public class Form : ContainerControl
{
    public DialogResult DialogResult { get; set; }
    public FormBorderStyle FormBorderStyle { get; set; } = FormBorderStyle.Sizable;
    public FormStartPosition StartPosition { get; set; } = FormStartPosition.WindowsDefaultLocation;
    public bool MaximizeBox { get; set; } = true;
    public bool MinimizeBox { get; set; } = true;
    public bool ShowInTaskbar { get; set; } = true;
    public bool TopMost { get; set; }
    public Control? AcceptButton { get; set; }
    public Control? CancelButton { get; set; }

    public DialogResult ShowDialog() => ShowDialog(null);
    public DialogResult ShowDialog(IWin32Window? owner)
    {
        _ = owner;
        return DialogResult == DialogResult.None ? DialogResult.Cancel : DialogResult;
    }

    public void Close() { }
}

public class Button : Control
{
    public DialogResult DialogResult { get; set; }
    public void PerformClick() => OnClick(EventArgs.Empty);
}

public class Label : Control
{
}

public class TextBox : Control
{
    public bool ReadOnly { get; set; }
    public bool Multiline { get; set; }
    public int MaxLength { get; set; } = 32767;
    public char PasswordChar { get; set; }
    public void Clear() => Text = string.Empty;
}

public class CheckBox : Control
{
    public bool Checked { get; set; }
    public CheckState CheckState { get; set; }
    public bool ThreeState { get; set; }

    public event EventHandler? CheckedChanged;
    protected virtual void OnCheckedChanged(EventArgs e) => CheckedChanged?.Invoke(this, e);
}

public class ComboBox : Control
{
    public List<object> Items { get; } = new();
    public int SelectedIndex { get; set; } = -1;
    public object? SelectedItem { get; set; }

    public event EventHandler? SelectedIndexChanged;
    protected virtual void OnSelectedIndexChanged(EventArgs e) => SelectedIndexChanged?.Invoke(this, e);
}

public class ListBox : Control
{
    public List<object> Items { get; } = new();
    public int SelectedIndex { get; set; } = -1;
    public object? SelectedItem { get; set; }

    public event EventHandler? SelectedIndexChanged;
    protected virtual void OnSelectedIndexChanged(EventArgs e) => SelectedIndexChanged?.Invoke(this, e);
}

public class Panel : Control
{
    public bool AutoScroll { get; set; }
}

public class GroupBox : Control
{
}

public class ProgressBar : Control
{
    public int Minimum { get; set; }
    public int Maximum { get; set; } = 100;
    public int Value { get; set; }
    public int Step { get; set; } = 10;

    public void PerformStep() => Value = Math.Min(Maximum, Value + Step);
    public void Increment(int value) => Value = Math.Clamp(Value + value, Minimum, Maximum);
}
