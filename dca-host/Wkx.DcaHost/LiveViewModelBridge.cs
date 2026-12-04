using System.Collections;
using System.ComponentModel;
using System.Reflection;
using System.Windows.Input;
using Wkx.UiShim;

namespace Wkx.DcaHost;

/// <summary>
/// Clean-room MVVM bridge connecting hydrated <see cref="UiControl"/> trees to a live .NET ViewModel:
/// binds dotted property paths, collections (<see cref="IEnumerable"/>), <see cref="ICommand"/> actions,
/// and <see cref="INotifyPropertyChanged"/> updates back to browser WebSocket pushes.
/// </summary>
public sealed class LiveViewModelBridge : IDisposable
{
    private readonly UiControl _root;
    private readonly object _viewModel;
    private readonly Func<Task> _pushUiUpdate;
    private readonly Func<string, string, Task>? _sendToast;
    private readonly List<UiControl> _allControls;
    private readonly List<(UiControl Control, string Path)> _boundValueControls = [];
    private readonly List<(UiButton Button, ICommand Command, string Name)> _boundCommands = [];
    private readonly INotifyPropertyChanged? _inpc;
    private bool _isDispatching;

    public LiveViewModelBridge(
        UiControl root,
        object viewModel,
        Func<Task> pushUiUpdate,
        Func<string, string, Task>? sendToast = null)
    {
        _root = root;
        _viewModel = viewModel;
        _pushUiUpdate = pushUiUpdate;
        _sendToast = sendToast;
        _allControls = CollectAll(root);

        AttachBindings();

        if (_viewModel is INotifyPropertyChanged inpc)
        {
            _inpc = inpc;
            _inpc.PropertyChanged += OnViewModelPropertyChanged;
        }
    }

    public int BoundControlCount => _boundValueControls.Count;
    public int BoundCommandCount => _boundCommands.Count;

    /// <summary>
    /// Evaluates BAML <see cref="UiControl.BindingPath"/> expressions within a dynamically
    /// switched view subtree against <paramref name="dataContext"/> and its direct child object graph,
    /// ensuring lazy-initialized ViewModel collections are materialized on view load.
    /// </summary>
    public static int EvaluateBindings(UiControl root, object dataContext)
    {
        const int maxDepth = 2;
        const int maxCandidates = 16;

        var contexts = new List<object> { dataContext };
        var queue = new Queue<(object Obj, int Depth)>();
        queue.Enqueue((dataContext, 0));

        static bool ShouldTraverseType(Type t)
        {
            if (t.IsPrimitive || t.IsEnum || t == typeof(string) || typeof(Type).IsAssignableFrom(t))
            {
                return false;
            }
            var ns = t.Namespace;
            return string.IsNullOrEmpty(ns) || !ns.StartsWith("System", StringComparison.Ordinal);
        }

        void EnqueueCandidate(object? obj, int nextDepth)
        {
            if (obj is null || contexts.Count >= maxCandidates) return;
            if (!ShouldTraverseType(obj.GetType())) return;
            if (contexts.Any(c => ReferenceEquals(c, obj))) return;
            contexts.Add(obj);
            if (nextDepth < maxDepth)
            {
                queue.Enqueue((obj, nextDepth));
            }
        }

        while (queue.Count > 0 && contexts.Count < maxCandidates)
        {
            var (cur, depth) = queue.Dequeue();
            if (depth >= maxDepth) continue;

            foreach (var prop in cur.GetType().GetProperties(BindingFlags.Public | BindingFlags.Instance))
            {
                if (!prop.CanRead || prop.GetIndexParameters().Length != 0) continue;
                object? val;
                try
                {
                    val = prop.GetValue(cur);
                }
                catch
                {
                    continue;
                }
                if (val is null) continue;

                if (val is IEnumerable seq and not string)
                {
                    foreach (var item in seq)
                    {
                        if (item is not null)
                        {
                            EnqueueCandidate(item, depth + 1);
                            break;
                        }
                    }
                }
                else
                {
                    EnqueueCandidate(val, depth + 1);
                }

                if (contexts.Count >= maxCandidates) break;
            }
        }

        var evaluated = 0;
        foreach (var ctrl in CollectAll(root))
        {
            if (string.IsNullOrWhiteSpace(ctrl.BindingPath)) continue;
            foreach (var ctx in contexts)
            {
                if (TryResolvePath(ctx, ctrl.BindingPath, out _))
                {
                    evaluated++;
                    break;
                }
            }
        }

        return evaluated;
    }

    public IReadOnlyCollection<UiControl> BoundControls
        => _boundValueControls.Select(x => x.Control)
            .Concat(_boundCommands.Select(x => (UiControl)x.Button))
            .Distinct<UiControl>(ReferenceEqualityComparer.Instance)
            .ToArray();

    public IReadOnlyList<string> BoundBindings
        => _boundValueControls
            .Select(x => $"{x.Control.GetType().Name}({x.Control.ControlName ?? x.Control.Text ?? x.Control.Id}) => {x.Path}")
            .ToArray();

    public IReadOnlyList<string> BoundCommandNames
        => _boundCommands
            .Select(x => $"{x.Button.Text ?? x.Button.ControlName ?? x.Button.Id} => {x.Name}")
            .ToArray();

    private void AttachBindings()
    {
        foreach (var ctrl in _allControls)
        {
            switch (ctrl)
            {
                case UiLabel lbl when !string.IsNullOrWhiteSpace(lbl.BindingPath):
                    if (TryResolvePath(_viewModel, lbl.BindingPath, out _))
                    {
                        _boundValueControls.Add((lbl, lbl.BindingPath));
                    }
                    break;

                case UiTextBox tb when !string.IsNullOrWhiteSpace(tb.BindingPath):
                    if (TryResolvePath(_viewModel, tb.BindingPath, out _))
                    {
                        var path = tb.BindingPath;
                        _boundValueControls.Add((tb, path));
                        tb.OnValueChanged = async newVal =>
                        {
                            TrySetPath(_viewModel, path, newVal);
                            RefreshFromViewModel();
                            await Task.CompletedTask;
                        };
                    }
                    break;

                case UiComboBox cb:
                {
                    var itemsPath = cb.BindingPath;
                    if (!string.IsNullOrWhiteSpace(itemsPath) &&
                        TryResolvePath(_viewModel, itemsPath, out var val) &&
                        val is IEnumerable and not string)
                    {
                        _boundValueControls.Add((cb, itemsPath));
                    }
                    break;
                }

                case UiDataGrid dg:
                {
                    var itemsPath = dg.BindingPath;
                    if (!string.IsNullOrWhiteSpace(itemsPath) &&
                        TryResolvePath(_viewModel, itemsPath, out var val) &&
                        val is IEnumerable and not string)
                    {
                        _boundValueControls.Add((dg, itemsPath));
                    }
                    break;
                }

                case UiButton btn:
                    if (TryResolveCommand(btn, out var cmd, out var cmdName))
                    {
                        _boundCommands.Add((btn, cmd, cmdName));
                        btn.Enabled = CanExecuteSafe(cmd);
                        btn.OnClick = async () =>
                        {
                            _isDispatching = true;
                            try
                            {
                                if (CanExecuteSafe(cmd))
                                {
                                    cmd.Execute(null);
                                }
                                RefreshFromViewModel();
                            }
                            catch (Exception ex)
                            {
                                if (_sendToast is not null)
                                {
                                    await _sendToast($"Command '{cmdName}' failed: {ex.Message}", "error");
                                }
                            }
                            finally
                            {
                                _isDispatching = false;
                            }
                        };
                    }
                    break;
            }
        }

        RefreshFromViewModel();
    }

    public void RefreshFromViewModel()
    {
        foreach (var (ctrl, path) in _boundValueControls)
        {
            if (!TryResolvePath(_viewModel, path, out var val)) continue;

            switch (ctrl)
            {
                case UiLabel lbl:
                    lbl.Text = val?.ToString() ?? string.Empty;
                    break;

                case UiTextBox tb:
                    tb.Value = val?.ToString() ?? string.Empty;
                    break;

                case UiComboBox cb when val is IEnumerable seq and not string:
                    cb.Options.Clear();
                    foreach (var item in seq)
                    {
                        if (item is null) continue;
                        var text = ReadItemDisplayText(item);
                        if (!string.IsNullOrWhiteSpace(text))
                        {
                            cb.Options.Add(text);
                        }
                    }
                    if (cb.Options.Count > 0 && !cb.Options.Contains(cb.Value))
                    {
                        cb.Value = cb.Options[0];
                    }
                    break;

                case UiDataGrid dg when val is IEnumerable seq and not string:
                    dg.Rows.Clear();
                    var cols = dg.Columns;
                    foreach (var item in seq)
                    {
                        if (item is null) continue;
                        dg.Rows.Add(ProjectItemRow(item, cols));
                    }
                    break;
            }
        }

        foreach (var (btn, cmd, _) in _boundCommands)
        {
            btn.Enabled = CanExecuteSafe(cmd);
        }
    }

    private void OnViewModelPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        RefreshFromViewModel();
        if (!_isDispatching)
        {
            _ = SafePushUpdateAsync();
        }
    }

    private async Task SafePushUpdateAsync()
    {
        try
        {
            await _pushUiUpdate();
        }
        catch
        {
            // Ignore transient socket close during background ViewModel updates
        }
    }

    private bool TryResolveCommand(UiButton btn, out ICommand command, out string matchedName)
    {
        var candidates = new List<string>();
        if (!string.IsNullOrWhiteSpace(btn.CommandPath)) candidates.Add(btn.CommandPath);
        if (!string.IsNullOrWhiteSpace(btn.ControlName))
        {
            candidates.Add(btn.ControlName);
            candidates.Add(btn.ControlName + "Command");
        }
        if (!string.IsNullOrWhiteSpace(btn.Text))
        {
            var compact = btn.Text.Replace(" ", "", StringComparison.Ordinal);
            candidates.Add(compact);
            candidates.Add(compact + "Command");
            candidates.Add("Cmd" + compact);
        }

        foreach (var candidate in candidates)
        {
            if (TryResolvePath(_viewModel, candidate, out var resolved) && resolved is ICommand cmd)
            {
                command = cmd;
                matchedName = candidate;
                return true;
            }
        }

        command = null!;
        matchedName = string.Empty;
        return false;
    }

    public static bool TryResolvePath(object root, string path, out object? value)
    {
        value = null;
        if (string.IsNullOrWhiteSpace(path)) return false;

        object? current = root;
        foreach (var segment in path.Split('.', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
        {
            if (current is null) return false;
            var prop = FindProperty(current.GetType(), segment);
            if (prop is null || !prop.CanRead) return false;

            try
            {
                current = prop.GetValue(current);
            }
            catch
            {
                return false;
            }
        }

        value = current;
        return true;
    }

    public static bool TrySetPath(object root, string path, object? value)
    {
        if (string.IsNullOrWhiteSpace(path)) return false;
        var parts = path.Split('.', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        if (parts.Length == 0) return false;

        object? current = root;
        for (var i = 0; i < parts.Length - 1; i++)
        {
            if (current is null) return false;
            var navProp = FindProperty(current.GetType(), parts[i]);
            if (navProp is null || !navProp.CanRead) return false;
            try
            {
                current = navProp.GetValue(current);
            }
            catch
            {
                return false;
            }
        }

        if (current is null) return false;
        var leaf = FindProperty(current.GetType(), parts[^1]);
        if (leaf is null || !leaf.CanWrite) return false;

        try
        {
            var converted = value;
            if (value is not null && !leaf.PropertyType.IsInstanceOfType(value))
            {
                var targetType = Nullable.GetUnderlyingType(leaf.PropertyType) ?? leaf.PropertyType;
                converted = Convert.ChangeType(value, targetType);
            }
            leaf.SetValue(current, converted);
            return true;
        }
        catch
        {
            return false;
        }
    }

    private static PropertyInfo? FindProperty(Type type, string name)
        => type.GetProperty(name, BindingFlags.Public | BindingFlags.Instance)
           ?? type.GetProperty(name, BindingFlags.Public | BindingFlags.Instance | BindingFlags.IgnoreCase);

    private static bool CanExecuteSafe(ICommand cmd)
    {
        try
        {
            return cmd.CanExecute(null);
        }
        catch
        {
            return true;
        }
    }

    private static string ReadItemDisplayText(object item)
    {
        var type = item.GetType();
        if (type.IsPrimitive || item is string) return item.ToString() ?? string.Empty;
        foreach (var name in new[] { "DisplayName", "Name", "Description", "Title", "Label" })
        {
            var prop = FindProperty(type, name);
            if (prop?.CanRead == true)
            {
                var v = prop.GetValue(item)?.ToString();
                if (!string.IsNullOrWhiteSpace(v)) return v;
            }
        }
        return item.ToString() ?? string.Empty;
    }

    private static List<string> ProjectItemRow(object item, List<string> columns)
    {
        var row = new List<string>(columns.Count);
        var type = item.GetType();
        if (type.IsPrimitive || item is string)
        {
            row.Add(item.ToString() ?? string.Empty);
            while (row.Count < columns.Count) row.Add("—");
            return row;
        }

        foreach (var col in columns)
        {
            var propName = col.Replace(" ", "", StringComparison.Ordinal);
            var prop = FindProperty(type, col) ?? FindProperty(type, propName);
            if (prop?.CanRead == true)
            {
                row.Add(prop.GetValue(item)?.ToString() ?? string.Empty);
            }
            else if (row.Count == 0)
            {
                row.Add(ReadItemDisplayText(item));
            }
            else
            {
                row.Add("—");
            }
        }
        return row;
    }

    private static List<UiControl> CollectAll(UiControl root)
    {
        var list = new List<UiControl>();
        var stack = new Stack<UiControl>();
        stack.Push(root);
        while (stack.Count > 0)
        {
            var cur = stack.Pop();
            list.Add(cur);
            for (var i = cur.Children.Count - 1; i >= 0; i--)
            {
                stack.Push(cur.Children[i]);
            }
        }
        return list;
    }

    public void Dispose()
    {
        if (_inpc is not null)
        {
            _inpc.PropertyChanged -= OnViewModelPropertyChanged;
        }
    }
}
