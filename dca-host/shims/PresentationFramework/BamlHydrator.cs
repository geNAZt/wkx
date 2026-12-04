using System.Collections;
using System.Globalization;
using System.Reflection;
using System.Resources;
using System.Text;
using Wkx.UiShim;

namespace System.Windows.Markup;

/// <summary>
/// Clean-room reader for Microsoft <c>[MS-BAML]</c> streams embedded in WPF <c>*.g.resources</c>,
/// hydrating BAML element trees directly into <see cref="UiControl"/> virtual DOM nodes.
/// </summary>
public static class BamlHydrator
{
    public static Dictionary<string, UiControl> HydrateAssemblyBamlResources(Assembly assembly)
    {
        var result = new Dictionary<string, UiControl>(StringComparer.OrdinalIgnoreCase);
        var resourceLookup = BuildResourceLookup(assembly);

        foreach (var resName in assembly.GetManifestResourceNames())
        {
            if (!resName.EndsWith(".g.resources", StringComparison.OrdinalIgnoreCase)) continue;
            using var stream = assembly.GetManifestResourceStream(resName);
            if (stream is null) continue;

            using var reader = new ResourceReader(stream);
            foreach (DictionaryEntry entry in reader)
            {
                if (entry.Key is not string key || !key.EndsWith(".baml", StringComparison.OrdinalIgnoreCase))
                {
                    continue;
                }

                byte[]? bamlBytes = ReadResourceEntryBytes(reader, key, entry.Value);
                if (bamlBytes is null || bamlBytes.Length < 20) continue;

                using var ms = new MemoryStream(bamlBytes, writable: false);
                var title = FormatViewTitle(key);
                var hydrated = HydrateBamlStreamCore(ms, title, resourceLookup, assembly);
                if (hydrated is not null && HasRenderableContent(hydrated))
                {
                    result[key] = hydrated;
                }
            }
        }

        return result;
    }

    public static UiControl? HydrateByUri(Assembly assembly, Uri resourceLocator)
    {
        var bamlKey = ExtractBamlKey(resourceLocator);
        var map = HydrateAssemblyBamlResources(assembly);
        if (map.TryGetValue(bamlKey, out var exact)) return exact;
        return map.FirstOrDefault(kv => kv.Key.EndsWith("/" + Path.GetFileName(bamlKey), StringComparison.OrdinalIgnoreCase)).Value;
    }

    public static UiControl? HydrateAndConnect(
        object component,
        Uri resourceLocator,
        List<string>? connectionLog = null)
    {
        var asm = component.GetType().Assembly;
        var bamlKey = ExtractBamlKey(resourceLocator);
        var bamlBytes = FindBamlBytes(asm, bamlKey);
        var resourceLookup = BuildResourceLookup(asm);

        ParsedElement? rootEl = null;
        if (bamlBytes is { Length: >= 20 })
        {
            using var ms = new MemoryStream(bamlBytes, writable: false);
            rootEl = ParseBamlElementTree(ms, resourceLookup);
        }

        if (rootEl is not null && component is IComponentConnector connector)
        {
            var hostElement = component as FrameworkElement;
            hostElement?.ConnectedControls.Clear();

            if (hostElement is not null && hostElement.Parent is null && Application.Current?.MainWindow is { } mw)
            {
                hostElement.Parent = mw;
            }

            if (rootEl.ConnectionId is int rootId)
            {
                InvokeConnect(connector, rootId, component, rootEl, connectionLog);
                hostElement?.ConnectedControls.Add((rootId, rootEl.Name, component));
            }

            foreach (var child in rootEl.Children)
            {
                ConnectElementTree(child, component, component, connector, asm, hostElement, connectionLog);
            }
        }

        if (rootEl is null || rootEl.TypeName == "ResourceDictionary")
        {
            return null;
        }
        var ctrl = rootEl.ToVirtualControl();
        var fallbackTitle = FormatViewTitle(bamlKey);
        if (string.IsNullOrWhiteSpace(ctrl.Text) && !string.IsNullOrWhiteSpace(fallbackTitle))
        {
            ctrl.Text = fallbackTitle;
        }
        return ctrl;
    }

    private static string ExtractBamlKey(Uri resourceLocator)
    {
        var raw = resourceLocator.OriginalString.Replace('\\', '/');
        var marker = ";component/";
        var idx = raw.IndexOf(marker, StringComparison.OrdinalIgnoreCase);
        var rel = idx >= 0 ? raw[(idx + marker.Length)..] : raw.TrimStart('/');
        return rel.EndsWith(".xaml", StringComparison.OrdinalIgnoreCase)
            ? rel[..^5] + ".baml"
            : rel;
    }

    private static byte[]? FindBamlBytes(Assembly assembly, string bamlKey)
    {
        var fileNameMatchKey = "/" + Path.GetFileName(bamlKey);
        byte[]? fallback = null;
        foreach (var resName in assembly.GetManifestResourceNames())
        {
            if (!resName.EndsWith(".g.resources", StringComparison.OrdinalIgnoreCase)) continue;
            using var stream = assembly.GetManifestResourceStream(resName);
            if (stream is null) continue;

            using var reader = new ResourceReader(stream);
            foreach (DictionaryEntry entry in reader)
            {
                if (entry.Key is not string key || !key.EndsWith(".baml", StringComparison.OrdinalIgnoreCase))
                {
                    continue;
                }
                if (string.Equals(key, bamlKey, StringComparison.OrdinalIgnoreCase))
                {
                    return ReadResourceEntryBytes(reader, key, entry.Value);
                }
                if (fallback is null && key.EndsWith(fileNameMatchKey, StringComparison.OrdinalIgnoreCase))
                {
                    fallback = ReadResourceEntryBytes(reader, key, entry.Value);
                }
            }
        }
        return fallback;
    }

    private static bool ContainsAnyConnectionId(ParsedElement el)
    {
        if (el.ConnectionId is not null) return true;
        foreach (var ch in el.Children)
        {
            if (ContainsAnyConnectionId(ch)) return true;
        }
        return false;
    }

    private static void ConnectElementTree(
        ParsedElement el,
        object? parentWpf,
        object rootComponent,
        IComponentConnector connector,
        Assembly asm,
        FrameworkElement? hostElement,
        List<string>? connectionLog)
    {
        if (!ContainsAnyConnectionId(el)) return;

        var target = ResolveOrCreateWpfControl(el, parentWpf, asm);
        if (!ReferenceEquals(target, rootComponent) &&
            target is FrameworkElement childFe &&
            parentWpf is DependencyObject parentDep &&
            childFe.Parent is null)
        {
            childFe.Parent = parentDep;
        }

        if (parentWpf is not null)
        {
            switch (parentWpf)
            {
                case Controls.ListView parentLv when target is Controls.ViewBase vb && parentLv.View is null:
                    parentLv.View = vb;
                    break;
                case Controls.GridView parentGv when target is Controls.GridViewColumn gvCol && !parentGv.Columns.Contains(gvCol):
                    parentGv.Columns.Add(gvCol);
                    break;
                default:
                    if (el.OwnerComplexProperty is null or "Content" or "Child" or "Items")
                    {
                        switch (parentWpf)
                        {
                            case Controls.Panel panel when target is UIElement uiEl:
                                panel.Children.Add(uiEl);
                                break;
                            case Controls.Border border when target is UIElement borderChild && border.Child is null:
                                border.Child = borderChild;
                                break;
                            case Controls.MenuItem parentMenuItem:
                                parentMenuItem.Items.Add(target);
                                break;
                            case Controls.ItemsControl itemsCtrl:
                                itemsCtrl.Items.Add(target);
                                break;
                            case Controls.ContentControl contentCtrl when contentCtrl.Content is null:
                                contentCtrl.Content = target;
                                break;
                        }
                    }
                    break;
            }
        }

        if (el.ConnectionId is int cid)
        {
            InvokeConnect(connector, cid, target, el, connectionLog);
            hostElement?.ConnectedControls.Add((cid, el.Name, target));
        }

        foreach (var child in el.Children)
        {
            ConnectElementTree(child, target, rootComponent, connector, asm, hostElement, connectionLog);
        }
    }

    private static object ResolveOrCreateWpfControl(ParsedElement el, object? parentWpf, Assembly componentAsm)
    {
        var shortName = ShortTypeName(el.TypeName);
        if (parentWpf is Controls.ListView parentLv &&
            parentLv.View is Controls.GridView existingGv &&
            string.Equals(shortName, "GridView", StringComparison.Ordinal))
        {
            return existingGv;
        }
        if (parentWpf is Controls.GridView gv &&
            string.Equals(shortName, "GridViewColumn", StringComparison.Ordinal))
        {
            var colHeader = ResolveGridViewColumnHeader(el);
            var match = gv.Columns.FirstOrDefault(c =>
                Equals(c.Header, colHeader) ||
                (!string.IsNullOrWhiteSpace(el.BindingPath) &&
                 c.DisplayMemberBinding is Data.Binding b &&
                 string.Equals(b.Path?.Path, el.BindingPath, StringComparison.Ordinal)));
            if (match is not null)
            {
                return match;
            }
        }
        return CreateWpfControlForElement(el, componentAsm);
    }

    private static void InvokeConnect(
        IComponentConnector connector,
        int connectionId,
        object target,
        ParsedElement el,
        List<string>? connectionLog)
    {
        try
        {
            connector.Connect(connectionId, target);
            connectionLog?.Add($"Connected #{connectionId} ({el.TypeName} '{el.Name ?? string.Empty}') => {target.GetType().Name}");
        }
        catch (Exception ex)
        {
            var rootEx = ex is TargetInvocationException tie && tie.InnerException is not null ? tie.InnerException : ex;
            connectionLog?.Add($"Connect #{connectionId} ({el.TypeName} '{el.Name ?? string.Empty}') failed: {rootEx.GetType().Name}: {rootEx.Message.Split('\n')[0].Trim()}");
        }
    }

    private static object CreateWpfControlForElement(ParsedElement el, Assembly componentAsm)
    {
        var shortName = ShortTypeName(el.TypeName);
        object? created = shortName switch
        {
            "Button" => new Controls.Button(),
            "ToggleButton" => new Controls.Primitives.ToggleButton(),
            "CheckBox" => new Controls.CheckBox(),
            "RadioButton" => new Controls.RadioButton(),
            "ComboBox" => new Controls.ComboBox(),
            "ComboBoxItem" => new Controls.ComboBoxItem(),
            "TextBox" => new Controls.TextBox(),
            "PasswordBox" => new Controls.PasswordBox(),
            "RichTextBox" => new Controls.RichTextBox(),
            "TextBlock" => new Controls.TextBlock(),
            "Label" => new Controls.Label(),
            "ProgressBar" => new Controls.ProgressBar(),
            "Slider" => new Controls.Slider(),
            "DataGrid" => new Controls.DataGrid(),
            "TreeView" => new Controls.TreeView(),
            "TreeViewItem" => new Controls.TreeViewItem(),
            "ListBox" => new Controls.ListBox(),
            "ListBoxItem" => new Controls.ListBoxItem(),
            "ListView" => new Controls.ListView(),
            "GridView" => new Controls.GridView(),
            "GridViewColumn" => CreateGridViewColumn(el),
            "TabControl" => new Controls.TabControl(),
            "TabItem" => new Controls.TabItem(),
            "ToolBar" => new Controls.ToolBar(),
            "Menu" => new Controls.Menu(),
            "ContextMenu" => new Controls.ContextMenu(),
            "MenuItem" => new Controls.MenuItem(),
            "DockPanel" => new Controls.DockPanel(),
            "StackPanel" => new Controls.StackPanel(),
            "Grid" => new Controls.Grid(),
            "WrapPanel" => new Controls.WrapPanel(),
            "Canvas" => new Controls.Canvas(),
            "Border" => new Controls.Border(),
            "GroupBox" => new Controls.GroupBox(),
            "Expander" => new Controls.Expander(),
            "ScrollViewer" => new Controls.ScrollViewer(),
            "ContentControl" => new Controls.ContentControl(),
            "UserControl" => new Controls.UserControl(),
            "Window" => new Window(),
            "Image" => new Controls.Image(),
            "Separator" => new Controls.Separator(),
            "StatusBar" => new Controls.StatusBar(),
            "StatusBarItem" => new Controls.StatusBarItem(),
            "Popup" => new Controls.Primitives.Popup(),
            _ => TryInstantiateBySimpleName(componentAsm, shortName)
                 ?? TryInstantiateBySimpleName(typeof(FrameworkElement).Assembly, shortName)
                 ?? new FrameworkElement(),
        };

        if (created is FrameworkElement fe)
        {
            if (!string.IsNullOrEmpty(el.Name))
            {
                fe.Name = el.Name;
            }
            var labelText = el.Header ?? el.Content ?? el.Text ?? el.Title;
            if (string.IsNullOrWhiteSpace(labelText) &&
                (fe is Controls.MenuItem || (fe is Controls.Button && !el.Children.Any(ContainsAnyConnectionId))))
            {
                labelText = ParsedElement.ExtractDescendantText(el);
            }
            if (!string.IsNullOrEmpty(labelText))
            {
                switch (fe)
                {
                    case Controls.HeaderedContentControl hcc:
                        hcc.Header = labelText;
                        break;
                    case Controls.ContentControl cc when !el.Children.Any(ContainsAnyConnectionId):
                        cc.Content = labelText;
                        break;
                    case Controls.TextBlock tb:
                        tb.Text = labelText;
                        break;
                    case Controls.TextBox txtBox:
                        txtBox.Text = labelText;
                        break;
                }
            }
        }

        if (created is Controls.ListView lv)
        {
            HydrateListViewGridView(lv, el);
        }

        return created;
    }

    private static Controls.GridViewColumn CreateGridViewColumn(ParsedElement colEl)
    {
        var col = new Controls.GridViewColumn
        {
            Header = ResolveGridViewColumnHeader(colEl),
        };
        if (!string.IsNullOrWhiteSpace(colEl.BindingPath))
        {
            col.DisplayMemberBinding = new Data.Binding(colEl.BindingPath);
        }
        return col;
    }

    private static object? ResolveGridViewColumnHeader(ParsedElement colEl)
        => colEl.Header ?? colEl.Content ?? colEl.Text ?? ParsedElement.ExtractDescendantText(colEl) ?? colEl.Name;

    private static void HydrateListViewGridView(Controls.ListView lv, ParsedElement listViewEl)
    {
        if (lv.View is not null) return;

        var gridViewEl = FindDirectOrPropertyGridView(listViewEl);
        if (gridViewEl is not null)
        {
            var gv = new Controls.GridView();
            foreach (var child in gridViewEl.Children)
            {
                if (string.Equals(ShortTypeName(child.TypeName), "GridViewColumn", StringComparison.Ordinal))
                {
                    gv.Columns.Add(CreateGridViewColumn(child));
                }
            }
            lv.View = gv;
            return;
        }

        // Handle flattened GridViewColumn children if a BAML wrapper property node was omitted
        var directCols = listViewEl.Children
            .Where(c => string.Equals(ShortTypeName(c.TypeName), "GridViewColumn", StringComparison.Ordinal))
            .ToList();
        if (directCols.Count > 0)
        {
            var gv = new Controls.GridView();
            foreach (var colEl in directCols)
            {
                gv.Columns.Add(CreateGridViewColumn(colEl));
            }
            lv.View = gv;
        }
    }

    private static ParsedElement? FindDirectOrPropertyGridView(ParsedElement el)
    {
        foreach (var child in el.Children)
        {
            var shortName = ShortTypeName(child.TypeName);
            if (string.Equals(shortName, "GridView", StringComparison.Ordinal))
            {
                return child;
            }
            // Search inside property/wrapper nodes (e.g. ListView.View), but do not cross into nested items controls
            if (shortName is not ("ListView" or "DataGrid" or "TreeView" or "ListBox"))
            {
                var nested = FindDirectOrPropertyGridView(child);
                if (nested is not null) return nested;
            }
        }
        return null;
    }

    private static object? TryInstantiateBySimpleName(Assembly asm, string shortName)
    {
        try
        {
            var t = asm.GetTypes().FirstOrDefault(x =>
                !x.IsAbstract &&
                x.IsPublic &&
                string.Equals(x.Name, shortName, StringComparison.Ordinal));
            if (t is not null && t.GetConstructor(Type.EmptyTypes) is not null)
            {
                return Activator.CreateInstance(t);
            }
        }
        catch
        {
            // Ignore reflection/activation issues on unknown custom types
        }
        return null;
    }

    public static UiControl? HydrateBamlStream(Stream stream, string? fallbackTitle = null)
        => HydrateBamlStreamCore(stream, fallbackTitle, resourceLookup: null, assembly: null);

    internal static UiControl? HydrateBamlStreamCore(
        Stream stream,
        string? fallbackTitle,
        Dictionary<string, string>? resourceLookup,
        Assembly? assembly = null)
    {
        var rootEl = ParseBamlElementTree(stream, resourceLookup);
        if (rootEl is null || rootEl.TypeName == "ResourceDictionary")
        {
            return null;
        }
        var ctrl = rootEl.ToVirtualControl(assembly);
        ctrl.IsWindowRoot = IsWindowRootElement(rootEl, assembly);
        if (string.IsNullOrWhiteSpace(ctrl.Text) && !string.IsNullOrWhiteSpace(fallbackTitle))
        {
            ctrl.Text = fallbackTitle;
        }
        return ctrl;
    }

    private static bool IsWindowRootElement(ParsedElement rootEl, Assembly? assembly)
    {
        var shortName = ShortTypeName(rootEl.TypeName);
        if (string.Equals(shortName, "Window", StringComparison.Ordinal))
        {
            return true;
        }
        if (assembly is null)
        {
            return false;
        }
        try
        {
            var t = assembly.GetTypes().FirstOrDefault(x =>
                string.Equals(x.FullName, rootEl.TypeName, StringComparison.Ordinal) ||
                string.Equals(x.Name, shortName, StringComparison.Ordinal));
            return t is not null && typeof(Window).IsAssignableFrom(t);
        }
        catch
        {
            return false;
        }
    }

    private static ParsedElement? ParseBamlElementTree(
        Stream stream,
        Dictionary<string, string>? resourceLookup)
    {
        using var br = new BinaryReader(stream, Encoding.UTF8, leaveOpen: true);

        // 1. Validate [MS-BAML] header: Int32 length + "MSBAML" UTF-16LE + 3x(UInt16, UInt16)
        if (stream.Length < 16) return null;
        var sigLen = br.ReadInt32();
        if (sigLen is < 10 or > 64 || stream.Position + sigLen + 12 > stream.Length) return null;
        var sigBytes = br.ReadBytes(sigLen);
        var sigText = Encoding.Unicode.GetString(sigBytes);
        if (!sigText.StartsWith("MSBAML", StringComparison.Ordinal)) return null;
        br.ReadBytes(12); // reader, updater, writer versions

        var typeTable = new Dictionary<short, string>();
        var attrTable = new Dictionary<short, string>();
        var stringTable = new Dictionary<short, string>();
        var stack = new Stack<ParsedElement>();
        ParsedElement? rootEl = null;

        while (stream.Position < stream.Length)
        {
            var recType = br.ReadByte();
            switch (recType)
            {
                case 0x01: // DocumentStart (fixed 6B)
                    SkipBytes(stream, 6);
                    break;
                case 0x02: // DocumentEnd (fixed 0B)
                    goto Done;
                case 0x03: // ElementStart (fixed 3B: Int16 TypeId, Byte Flags)
                {
                    if (stream.Position + 3 > stream.Length) goto Done;
                    var typeId = br.ReadInt16();
                    _ = br.ReadByte();
                    var el = new ParsedElement(ResolveTypeName(typeId, typeTable));
                    if (stack.Count > 0)
                    {
                        var parent = stack.Peek();
                        el.OwnerComplexProperty = parent.ActiveComplexProperty;
                        parent.Children.Add(el);
                    }
                    else
                    {
                        rootEl ??= el;
                    }
                    stack.Push(el);
                    break;
                }
                case 0x04: // ElementEnd
                    if (stack.Count > 0)
                    {
                        var finished = stack.Pop();
                        if (stack.Count > 0)
                        {
                            TryFoldMarkupExtension(stack.Peek(), finished, resourceLookup);
                        }
                    }
                    break;
                case 0x05: // Property (variable)
                {
                    var endPos = ReadVariableRecordEnd(br, stream);
                    var attrId = br.ReadInt16();
                    var rawVal = br.ReadString();
                    if (stack.Count > 0)
                    {
                        ApplyParsedProperty(stack.Peek(), attrId, rawVal, attrTable, resourceLookup);
                    }
                    stream.Position = Math.Min(endPos, stream.Length);
                    break;
                }
                case 0x07: // PropertyComplexStart (fixed 2B)
                case 0x09: // PropertyArrayStart (fixed 2B)
                case 0x0B: // PropertyIListStart (fixed 2B)
                case 0x0D: // PropertyIDictionaryStart (fixed 2B)
                {
                    if (stream.Position + 2 > stream.Length) goto Done;
                    var attrId = br.ReadInt16();
                    if (stack.Count > 0)
                    {
                        stack.Peek().ActiveComplexProperty = ResolveAttrName(attrId, attrTable);
                    }
                    break;
                }
                case 0x08: // PropertyComplexEnd
                case 0x0A: // PropertyArrayEnd
                case 0x0C: // PropertyIListEnd
                case 0x0E: // PropertyIDictionaryEnd
                    if (stack.Count > 0)
                    {
                        stack.Peek().ActiveComplexProperty = null;
                    }
                    break;
                case 0x0F: // LiteralContent (variable)
                {
                    var endPos = ReadVariableRecordEnd(br, stream);
                    _ = br.ReadInt32();
                    var lit = ResolveResourceText(br.ReadString(), resourceLookup);
                    if (stack.Count > 0 && string.IsNullOrEmpty(stack.Peek().Text))
                    {
                        stack.Peek().Text = lit;
                    }
                    stream.Position = Math.Min(endPos, stream.Length);
                    break;
                }
                case 0x10: // Text (variable)
                case 0x11: // TextWithConverter (variable)
                {
                    var endPos = ReadVariableRecordEnd(br, stream);
                    var txt = ResolveResourceText(br.ReadString(), resourceLookup);
                    if (stack.Count > 0 && string.IsNullOrEmpty(stack.Peek().Text))
                    {
                        stack.Peek().Text = txt;
                    }
                    stream.Position = Math.Min(endPos, stream.Length);
                    break;
                }
                case 0x19: // DefAttribute (variable: String Value, Int16 NameId)
                {
                    var endPos = ReadVariableRecordEnd(br, stream);
                    var val = br.ReadString();
                    if (stack.Count > 0 && string.IsNullOrEmpty(stack.Peek().Name))
                    {
                        stack.Peek().Name = val;
                    }
                    stream.Position = Math.Min(endPos, stream.Length);
                    break;
                }
                case 0x1D: // TypeInfo (variable: Int16 TypeId, Int16 AssemblyId, String TypeFullName)
                case 0x1E: // TypeSerializerInfo (variable)
                {
                    var endPos = ReadVariableRecordEnd(br, stream);
                    var typeId = br.ReadInt16();
                    _ = br.ReadInt16();
                    var fullName = br.ReadString();
                    typeTable[typeId] = ShortTypeName(fullName);
                    stream.Position = Math.Min(endPos, stream.Length);
                    break;
                }
                case 0x1F: // AttributeInfo (variable: Int16 AttrId, Int16 OwnerTypeId, Byte Usage, String Name)
                {
                    var endPos = ReadVariableRecordEnd(br, stream);
                    var attrId = br.ReadInt16();
                    _ = br.ReadInt16();
                    _ = br.ReadByte();
                    var name = br.ReadString();
                    attrTable[attrId] = name;
                    stream.Position = Math.Min(endPos, stream.Length);
                    break;
                }
                case 0x20: // StringInfo (variable: Int16 StringId, String Value)
                {
                    var endPos = ReadVariableRecordEnd(br, stream);
                    var strId = br.ReadInt16();
                    stringTable[strId] = br.ReadString();
                    stream.Position = Math.Min(endPos, stream.Length);
                    break;
                }
                case 0x21: // PropertyStringReference (fixed 4B)
                {
                    if (stream.Position + 4 > stream.Length) goto Done;
                    var attrId = br.ReadInt16();
                    var strId = br.ReadInt16();
                    if (stack.Count > 0 && stringTable.TryGetValue(strId, out var rawVal))
                    {
                        ApplyParsedProperty(stack.Peek(), attrId, rawVal, attrTable, resourceLookup);
                    }
                    break;
                }
                case 0x22: // PropertyTypeReference (fixed 4B)
                    SkipBytes(stream, 4);
                    break;
                case 0x23: // PropertyWithExtension (fixed 6B: Int16 AttrId, Int16 ExtTypeIdAndFlags, Int16 ValueId)
                {
                    if (stream.Position + 6 > stream.Length) goto Done;
                    var attrId = br.ReadInt16();
                    var extId = br.ReadInt16();
                    var valueId = br.ReadInt16();
                    if (stack.Count > 0)
                    {
                        var extensionTypeId = (short)(extId & 0x0FFF);
                        var isStaticExt = extensionTypeId == 602 || (extId & 0x2000) != 0;
                        string? rawVal = null;
                        if (isStaticExt)
                        {
                            if (!attrTable.TryGetValue(valueId, out rawVal) &&
                                !stringTable.TryGetValue(valueId, out rawVal))
                            {
                                typeTable.TryGetValue(valueId, out rawVal);
                            }
                        }
                        else if (!stringTable.TryGetValue(valueId, out rawVal) &&
                                 !attrTable.TryGetValue(valueId, out rawVal))
                        {
                            typeTable.TryGetValue(valueId, out rawVal);
                        }

                        if (!string.IsNullOrWhiteSpace(rawVal))
                        {
                            var attrName = ResolveAttrName(attrId, attrTable);
                            var resolvedVal = ResolveResourceText(rawVal, resourceLookup);
                            var target = stack.Peek();
                            if (IsTrackedPropertyName(attrName))
                            {
                                target.SetPropertyFallback(attrName, resolvedVal);
                            }
                            else if (!string.Equals(resolvedVal, rawVal, StringComparison.Ordinal) &&
                                     string.IsNullOrWhiteSpace(target.Text))
                            {
                                target.Text = resolvedVal;
                            }
                        }
                    }
                    break;
                }
                case 0x24: // PropertyWithConverter (variable)
                {
                    var endPos = ReadVariableRecordEnd(br, stream);
                    var attrId = br.ReadInt16();
                    var rawVal = br.ReadString();
                    if (stack.Count > 0)
                    {
                        ApplyParsedProperty(stack.Peek(), attrId, rawVal, attrTable, resourceLookup);
                    }
                    stream.Position = Math.Min(endPos, stream.Length);
                    break;
                }
                case 0x25: // DeferableContentStart (fixed 4B Int32 size + deferred payload bytes)
                {
                    if (stream.Position + 4 > stream.Length) goto Done;
                    var deferredLen = br.ReadInt32();
                    if (deferredLen > 0) SkipBytes(stream, deferredLen);
                    break;
                }
                case 0x27: // DefAttributeKeyType (fixed 10B)
                    SkipBytes(stream, 10);
                    break;
                case 0x28: // KeyElementStart (fixed 9B)
                    SkipBytes(stream, 9);
                    break;
                case 0x29: // KeyElementEnd (fixed 0B)
                case 0x2A: // ConstructorParametersStart (fixed 0B)
                case 0x2B: // ConstructorParametersEnd (fixed 0B)
                case 0x31: // StaticResourceEnd (fixed 0B)
                    break;
                case 0x2C: // ConstructorParameterType (fixed 2B Int16)
                    SkipBytes(stream, 2);
                    break;
                case 0x2D: // ConnectionId (fixed 4B Int32)
                {
                    if (stream.Position + 4 > stream.Length) goto Done;
                    var connId = br.ReadInt32();
                    if (stack.Count > 0)
                    {
                        stack.Peek().ConnectionId = connId;
                    }
                    break;
                }
                case 0x2E: // ContentProperty (fixed 2B Int16)
                    SkipBytes(stream, 2);
                    break;
                case 0x2F: // NamedElementStart (variable: Int16 TypeId, String RuntimeName)
                {
                    var endPos = ReadVariableRecordEnd(br, stream);
                    var typeId = br.ReadInt16();
                    var elName = br.ReadString();
                    var el = new ParsedElement(ResolveTypeName(typeId, typeTable)) { Name = elName };
                    if (stack.Count > 0)
                    {
                        var parent = stack.Peek();
                        el.OwnerComplexProperty = parent.ActiveComplexProperty;
                        parent.Children.Add(el);
                    }
                    else
                    {
                        rootEl ??= el;
                    }
                    stack.Push(el);
                    stream.Position = Math.Min(endPos, stream.Length);
                    break;
                }
                case 0x30: // StaticResourceStart (fixed 3B)
                    SkipBytes(stream, 3);
                    break;
                case 0x32: // StaticResourceId (fixed 2B)
                    SkipBytes(stream, 2);
                    break;
                case 0x33: // TextWithId (variable: String Value or Int16 ValueId)
                {
                    var endPos = ReadVariableRecordEnd(br, stream);
                    string? txt = null;
                    var remaining = Math.Min(endPos, stream.Length) - stream.Position;
                    if (remaining == 2)
                    {
                        var strId = br.ReadInt16();
                        stringTable.TryGetValue(strId, out txt);
                    }
                    else if (remaining > 0)
                    {
                        txt = br.ReadString();
                    }

                    if (stack.Count > 0 && !string.IsNullOrEmpty(txt) && string.IsNullOrEmpty(stack.Peek().Text))
                    {
                        stack.Peek().Text = ResolveResourceText(txt, resourceLookup);
                    }
                    stream.Position = Math.Min(endPos, stream.Length);
                    break;
                }
                case 0x34: // PresentationOptionsAttribute (variable)
                {
                    var endPos = ReadVariableRecordEnd(br, stream);
                    stream.Position = Math.Min(endPos, stream.Length);
                    break;
                }
                case 0x35: // LineNumberAndPosition (fixed 8B)
                    SkipBytes(stream, 8);
                    break;
                case 0x36: // LinePosition (fixed 4B)
                    SkipBytes(stream, 4);
                    break;
                case 0x37: // OptimizedStaticResource (fixed 3B)
                    SkipBytes(stream, 3);
                    break;
                case 0x38: // PropertyWithStaticResourceId (fixed 4B)
                    SkipBytes(stream, 4);
                    break;
                case 0x1A: // EndAttributes
                    break;
                case 0x06: // PropertyCustom (variable)
                {
                    var endPos = ReadVariableRecordEnd(br, stream);
                    var dataEnd = Math.Min(endPos, stream.Length);
                    if (stream.Position + 4 <= dataEnd)
                    {
                        var attrId = br.ReadInt16();
                        var serializerTypeIdRaw = br.ReadInt16();
                        var attrName = ResolveAttrName(attrId, attrTable);
                        var remaining = dataEnd - stream.Position;
                        if (stack.Count > 0 && IsTrackedPropertyName(attrName) && remaining > 0)
                        {
                            ApplyCustomBinaryProperty(
                                stack.Peek(),
                                attrName,
                                (short)(serializerTypeIdRaw & 0x3FFF),
                                br,
                                remaining);
                        }
                    }
                    stream.Position = dataEnd;
                    break;
                }
                default:
                    // Remaining variable-length metadata records (RoutedEvent, ClrEvent, XmlnsProperty, etc.)
                    if (recType is >= 0x12 and <= 0x1C or 0x26)
                    {
                        var endPos = ReadVariableRecordEnd(br, stream);
                        stream.Position = Math.Min(endPos, stream.Length);
                    }
                    else
                    {
                        goto Done;
                    }
                    break;
            }
        }

    Done:
        return rootEl;
    }

    private static void ApplyCustomBinaryProperty(
        ParsedElement target,
        string attrName,
        short serializerTypeId,
        BinaryReader br,
        long remaining)
    {
        _ = serializerTypeId;
        try
        {
            if (string.Equals(attrName, "Margin", StringComparison.Ordinal))
            {
                if (remaining is 9 or 17 or 33)
                {
                    var variant = br.ReadByte();
                    if (remaining == 9 && variant <= 4)
                    {
                        var u = br.ReadDouble();
                        if (double.IsFinite(u))
                        {
                            target.SetProperty("Margin", u.ToString(CultureInfo.InvariantCulture));
                        }
                    }
                    else if (remaining == 17 && variant <= 4)
                    {
                        var lr = br.ReadDouble();
                        var tb = br.ReadDouble();
                        if (double.IsFinite(lr) && double.IsFinite(tb))
                        {
                            target.SetProperty("Margin", $"{lr.ToString(CultureInfo.InvariantCulture)},{tb.ToString(CultureInfo.InvariantCulture)}");
                        }
                    }
                    else if (remaining == 33 && variant <= 4)
                    {
                        var l = br.ReadDouble();
                        var t = br.ReadDouble();
                        var r = br.ReadDouble();
                        var b = br.ReadDouble();
                        if (double.IsFinite(l) && double.IsFinite(t) && double.IsFinite(r) && double.IsFinite(b))
                        {
                            target.SetProperty(
                                "Margin",
                                string.Join(',',
                                    l.ToString(CultureInfo.InvariantCulture),
                                    t.ToString(CultureInfo.InvariantCulture),
                                    r.ToString(CultureInfo.InvariantCulture),
                                    b.ToString(CultureInfo.InvariantCulture)));
                        }
                    }
                }
                else if (remaining == 32)
                {
                    var l = br.ReadDouble();
                    var t = br.ReadDouble();
                    var r = br.ReadDouble();
                    var b = br.ReadDouble();
                    if (double.IsFinite(l) && double.IsFinite(t) && double.IsFinite(r) && double.IsFinite(b))
                    {
                        target.SetProperty(
                            "Margin",
                            string.Join(',',
                                l.ToString(CultureInfo.InvariantCulture),
                                t.ToString(CultureInfo.InvariantCulture),
                                r.ToString(CultureInfo.InvariantCulture),
                                b.ToString(CultureInfo.InvariantCulture)));
                    }
                }
                return;
            }

            if (attrName is "Width" or "Height" or "Left" or "Top")
            {
                if (remaining == 8)
                {
                    var d = br.ReadDouble();
                    if (double.IsFinite(d) && d >= 0 && d < 100000)
                    {
                        target.SetProperty(attrName, d.ToString(CultureInfo.InvariantCulture));
                    }
                }
                else if (remaining == 9)
                {
                    var unit = br.ReadByte();
                    var d = br.ReadDouble();
                    if (unit <= 2 && double.IsFinite(d) && d >= 0 && d < 100000)
                    {
                        target.SetProperty(attrName, d.ToString(CultureInfo.InvariantCulture));
                    }
                }
                return;
            }

            if (attrName is "Row" or "Column" or "RowSpan" or "ColumnSpan")
            {
                int? num = remaining switch
                {
                    1 => br.ReadByte(),
                    2 => br.ReadInt16(),
                    4 => br.ReadInt32(),
                    _ => null,
                };
                if (num is >= 0 and < 1000)
                {
                    target.SetProperty(attrName, num.Value.ToString(CultureInfo.InvariantCulture));
                }
                return;
            }

            if (attrName is "Orientation" or "Visibility" or "HorizontalAlignment" or "VerticalAlignment")
            {
                int? ord = remaining switch
                {
                    1 => br.ReadByte(),
                    2 => br.ReadInt16(),
                    4 => br.ReadInt32(),
                    _ => null,
                };
                if (ord is not int v) return;
                string? mapped = attrName switch
                {
                    "Orientation" => v == 0 ? "Horizontal" : "Vertical",
                    "Visibility" => v switch { 0 => "Visible", 1 => "Hidden", 2 => "Collapsed", _ => null },
                    "HorizontalAlignment" => v switch { 0 => "Left", 1 => "Center", 2 => "Right", 3 => "Stretch", _ => null },
                    "VerticalAlignment" => v switch { 0 => "Top", 1 => "Center", 2 => "Bottom", 3 => "Stretch", _ => null },
                    _ => null,
                };
                if (mapped is not null)
                {
                    target.SetProperty(attrName, mapped);
                }
            }
        }
        catch
        {
            // Ignore malformed custom binary payloads; stream position is always clamped by caller
        }
    }

    private static void ApplyParsedProperty(
        ParsedElement target,
        short attrId,
        string rawVal,
        Dictionary<short, string> attrTable,
        Dictionary<string, string>? resourceLookup)
    {
        var attrName = ResolveAttrName(attrId, attrTable);
        var resolvedVal = ResolveResourceText(rawVal, resourceLookup);
        if (IsTrackedPropertyName(attrName))
        {
            target.SetProperty(attrName, resolvedVal);
        }
        else if (!string.Equals(resolvedVal, rawVal, StringComparison.Ordinal) &&
                 string.IsNullOrWhiteSpace(target.Text))
        {
            target.Text = resolvedVal;
        }
    }

    private static void TryFoldMarkupExtension(
        ParsedElement parent,
        ParsedElement child,
        Dictionary<string, string>? resourceLookup)
    {
        if (child.OwnerComplexProperty is not ("Header" or "Content" or "Text" or "ToolTip" or "Title" or "Command" or "Binding" or "ItemsSource"))
        {
            return;
        }

        var isStandardExtension = child.TypeName is "Binding" or "StaticExtension" or "DynamicResourceExtension" ||
            child.TypeName.EndsWith("Extension", StringComparison.Ordinal);
        var isLeafValueExtension = !child.ConnectionId.HasValue &&
            child.Children.Count == 0 &&
            !IsVisualElementType(child.TypeName) &&
            (!string.IsNullOrWhiteSpace(child.DefaultText) ||
             !string.IsNullOrWhiteSpace(child.Text) ||
             !string.IsNullOrWhiteSpace(child.Content) ||
             !string.IsNullOrWhiteSpace(child.Header));
        if (!isStandardExtension && !isLeafValueExtension)
        {
            return;
        }

        string? raw;
        if (child.OwnerComplexProperty is "Command" or "Binding" or "ItemsSource" ||
            string.Equals(child.TypeName, "Binding", StringComparison.Ordinal))
        {
            raw = child.BindingPath ?? child.Member ?? child.ResourceKey ?? child.DefaultText ?? child.Text ?? child.Content ?? child.Header;
        }
        else
        {
            raw = child.DefaultText ?? child.Text ?? child.Content ?? child.Header ?? child.BindingPath ?? child.Member ?? child.ResourceKey;
        }

        if (!string.IsNullOrWhiteSpace(raw))
        {
            parent.SetPropertyFallback(child.OwnerComplexProperty, ResolveResourceText(raw, resourceLookup));
        }
        parent.Children.Remove(child);
    }

    private static bool IsVisualElementType(string typeName)
        => ShortTypeName(typeName) is "Image" or "Path" or "Shape" or "Rectangle" or "Ellipse" or "Line"
            or "Polygon" or "Polyline" or "Separator" or "TextBlock" or "Label" or "Run" or "Span"
            or "Bold" or "Italic" or "Underline" or "AccessText" or "Border" or "Grid" or "UniformGrid"
            or "StackPanel" or "DockPanel" or "WrapPanel" or "Canvas" or "Panel" or "Button"
            or "ToggleButton" or "RepeatButton" or "CheckBox" or "RadioButton" or "ComboBox"
            or "ComboBoxItem" or "TextBox" or "PasswordBox" or "MenuItem" or "Menu" or "ContextMenu"
            or "ToolBar" or "ToolBarTray" or "DataGrid" or "ListBox" or "ListBoxItem" or "ListView"
            or "ListViewItem" or "TreeView" or "TreeViewItem" or "TabControl" or "TabItem"
            or "ProgressBar" or "Slider" or "Expander" or "GroupBox" or "ScrollViewer"
            or "UserControl" or "Window" or "ContentControl" or "ContentPresenter" or "Viewbox";

    private static Dictionary<string, string> BuildResourceLookup(Assembly assembly)
    {
        var map = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (var resName in assembly.GetManifestResourceNames())
        {
            if (!resName.EndsWith(".resources", StringComparison.OrdinalIgnoreCase) ||
                resName.EndsWith(".g.resources", StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }

            try
            {
                using var stream = assembly.GetManifestResourceStream(resName);
                if (stream is null) continue;
                using var reader = new ResourceReader(stream);
                var iter = reader.GetEnumerator();
                while (iter.MoveNext())
                {
                    try
                    {
                        if (iter.Key is string k && iter.Value is string v && !string.IsNullOrEmpty(k))
                        {
                            map.TryAdd(k, v);
                        }
                    }
                    catch
                    {
                        // Ignore non-deserializable non-string resource entries
                    }
                }
            }
            catch
            {
                // Ignore unreadable satellite/embedded resource streams
            }
        }
        return map;
    }

    private static string ResolveResourceText(string raw, Dictionary<string, string>? lookup)
    {
        if (string.IsNullOrWhiteSpace(raw) || lookup is null || lookup.Count == 0)
        {
            return raw;
        }
        if (lookup.TryGetValue(raw, out var exact))
        {
            return exact;
        }

        var trimmed = raw.Trim();
        if (trimmed.StartsWith("{", StringComparison.Ordinal) && trimmed.EndsWith("}", StringComparison.Ordinal))
        {
            trimmed = trimmed[1..^1].Trim();
        }
        var lastSpace = trimmed.LastIndexOf(' ');
        var candidate = lastSpace >= 0 ? trimmed[(lastSpace + 1)..] : trimmed;
        if (lookup.TryGetValue(candidate, out var byCandidate))
        {
            return byCandidate;
        }

        var dot = candidate.LastIndexOf('.');
        if (dot >= 0 && dot + 1 < candidate.Length &&
            lookup.TryGetValue(candidate[(dot + 1)..], out var byShortKey))
        {
            return byShortKey;
        }

        return raw;
    }

    private static bool IsTrackedPropertyName(string name)
        => name is "Name" or "Text" or "Content" or "Header" or "Title" or "ToolTip"
            or "Orientation" or "Path" or "Member" or "ResourceKey" or "Command" or "Source"
            or "Minimum" or "Maximum" or "Value" or "IsChecked" or "IsEnabled" or "Visibility"
            or "Binding" or "ItemsSource" or "Default" or "FallbackValue"
            or "Margin" or "Width" or "Height" or "HorizontalAlignment" or "VerticalAlignment"
            or "Row" or "Column" or "RowSpan" or "ColumnSpan" or "Left" or "Top";

    private static byte[]? ReadResourceEntryBytes(ResourceReader reader, string key, object? value)
    {
        if (value is Stream s)
        {
            using var ms = new MemoryStream();
            s.CopyTo(ms);
            return ms.ToArray();
        }
        if (value is byte[] bytes) return bytes;

        reader.GetResourceData(key, out _, out var rawData);
        if (rawData.Length > 4)
        {
            var len = BitConverter.ToInt32(rawData, 0);
            if (len > 0 && 4 + len <= rawData.Length)
            {
                return rawData.AsSpan(4, len).ToArray();
            }
        }
        return null;
    }

    private static long ReadVariableRecordEnd(BinaryReader br, Stream stream)
    {
        var recordBodyStart = stream.Position;
        var size = br.Read7BitEncodedInt();
        return recordBodyStart + Math.Max(0, size);
    }

    private static void SkipBytes(Stream stream, int count)
    {
        stream.Position = Math.Min(stream.Length, stream.Position + count);
    }

    private static string ShortTypeName(string fullName)
    {
        var comma = fullName.IndexOf(',');
        var clean = comma >= 0 ? fullName[..comma] : fullName;
        var dot = clean.LastIndexOf('.');
        return dot >= 0 ? clean[(dot + 1)..] : clean;
    }

    private static string ResolveTypeName(short typeId, Dictionary<short, string> typeTable)
    {
        if (typeTable.TryGetValue(typeId, out var name)) return name;
        if (typeId < 0)
        {
            var known = KnownElementName((short)(-typeId));
            return known ?? $"KnownType{-typeId}";
        }
        return $"Type{typeId}";
    }

    private static string ResolveAttrName(short attrId, Dictionary<short, string> attrTable)
    {
        if (attrTable.TryGetValue(attrId, out var name)) return name;
        if (attrId < 0)
        {
            return KnownPropertyName((short)(-attrId)) ?? $"Attr{-attrId}";
        }
        return $"Attr{attrId}";
    }

    private static string? KnownPropertyName(short id) => id switch
    {
        1 or 110 or 114 or 226 => "Text",
        7 => "Command",
        14 or 19 or 85 or 147 or 148 or 152 or 155 or 166 or 177 or 178 or 179 or 180 or 194 or 198 or 201 or 221 or 223 or 227 or 235 or 240 or 248 or 253 or 259 or 266 => "Content",
        47 => "Height",
        48 => "HorizontalAlignment",
        49 => "Margin",
        54 => "Name",
        56 => "VerticalAlignment",
        57 => "Width",
        61 => "Column",
        62 => "ColumnSpan",
        63 => "Row",
        64 => "RowSpan",
        65 or 67 or 71 => "Header",
        82 => "ItemsSource",
        124 => "Maximum",
        125 => "Minimum",
        126 => "Orientation",
        127 => "Value",
        133 => "IsEnabled",
        135 => "Visibility",
        _ => null,
    };

    private static string? KnownElementName(short id) => id switch
    {
        20 => "Binding",
        41 => "Bold",
        50 => "Border",
        55 => "Button",
        66 => "Canvas",
        74 => "CheckBox",
        90 => "ColumnDefinition",
        92 => "ComboBox",
        93 => "ComboBoxItem",
        100 => "ContentControl",
        105 => "ContextMenu",
        108 => "ControlTemplate",
        120 => "DataTemplate",
        163 => "DockPanel",
        189 => "DynamicResourceExtension",
        199 => "Expander",
        254 => "Grid",
        257 => "GridSplitter",
        258 => "GridView",
        259 => "GridViewColumn",
        264 => "GroupBox",
        269 => "HeaderedContentControl",
        270 => "HeaderedItemsControl",
        273 => "Hyperlink",
        281 => "Image",
        327 => "Italic",
        329 => "ItemsControl",
        346 => "Label",
        373 => "ListBox",
        374 => "ListBoxItem",
        377 => "ListView",
        378 => "ListViewItem",
        401 => "Menu",
        403 => "MenuItem",
        441 => "PasswordBox",
        489 => "ProgressBar",
        503 => "RadioButton",
        522 => "RepeatButton",
        524 => "ResourceDictionary",
        541 => "RowDefinition",
        542 => "Run",
        550 => "ScrollViewer",
        554 => "Separator",
        577 => "Slider",
        580 => "Span",
        601 => "StackPanel",
        602 => "StaticExtension",
        603 => "StaticResourceExtension",
        604 => "StatusBar",
        605 => "StatusBarItem",
        620 => "Style",
        623 => "TabControl",
        624 => "TabItem",
        638 => "TextBlock",
        639 => "TextBox",
        668 => "ToggleButton",
        669 => "ToolBar",
        672 => "ToolBarTray",
        686 => "TreeView",
        687 => "TreeViewItem",
        702 => "Underline",
        703 => "UniformGrid",
        706 => "UserControl",
        728 => "Viewbox",
        732 => "VirtualizingStackPanel",
        739 => "Window",
        742 => "WrapPanel",
        _ => null,
    };

    private static readonly string[] ViewSuffixes = ["view", "control", "dialog", "window"];
    private static readonly string[] LowerWordBoundaries =
        ["editor", "settings", "config", "manager", "details", "status", "setup", "panel", "wizard", "list"];

    private static string FormatViewTitle(string bamlKey)
    {
        var name = Path.GetFileNameWithoutExtension(bamlKey);
        if (string.IsNullOrWhiteSpace(name)) return bamlKey;

        foreach (var suffix in ViewSuffixes)
        {
            if (name.Length > suffix.Length && name.EndsWith(suffix, StringComparison.OrdinalIgnoreCase))
            {
                name = name[..^suffix.Length];
                break;
            }
        }

        // Insert spaces at camelCase/PascalCase boundaries and underscores/hyphens
        var sb = new StringBuilder(name.Length + 8);
        for (var i = 0; i < name.Length; i++)
        {
            var c = name[i];
            if (c is '_' or '-')
            {
                sb.Append(' ');
                continue;
            }
            if (i > 0 && char.IsUpper(c) && (char.IsLower(name[i - 1]) || (i + 1 < name.Length && char.IsLower(name[i + 1]))))
            {
                sb.Append(' ');
            }
            sb.Append(c);
        }

        var spaced = sb.ToString().Trim();
        if (!spaced.Contains(' '))
        {
            foreach (var word in LowerWordBoundaries)
            {
                var idx = spaced.IndexOf(word, StringComparison.OrdinalIgnoreCase);
                if (idx > 0 && idx + word.Length <= spaced.Length)
                {
                    spaced = spaced[..idx] + " " + spaced[idx..];
                    break;
                }
            }
        }

        var parts = spaced.Split(' ', StringSplitOptions.RemoveEmptyEntries);
        for (var i = 0; i < parts.Length; i++)
        {
            parts[i] = char.ToUpperInvariant(parts[i][0]) + parts[i][1..];
        }
        return parts.Length > 0 ? string.Join(' ', parts) : bamlKey;
    }

    private static bool HasRenderableContent(UiControl ctrl)
    {
        if (ctrl is UiLabel or UiButton or UiTextBox or UiCheckBox or UiComboBox
            or UiDataGrid or UiProgressBar or UiSlider or UiBadge)
        {
            return true;
        }
        if (ctrl is UiImage img)
        {
            return !string.IsNullOrWhiteSpace(img.ImageSrc) || img.ConnectionId is not null;
        }
        return ctrl.Children.Any(HasRenderableContent);
    }

    private sealed class ParsedElement(string typeName)
    {
        public string TypeName { get; } = typeName;
        public int? ConnectionId { get; set; }
        public string? Name { get; set; }
        public string? Text { get; set; }
        public string? Header { get; set; }
        public string? Content { get; set; }
        public string? Title { get; set; }
        public string? ToolTip { get; set; }
        public string? Orientation { get; set; }
        public string? BindingPath { get; set; }
        public string? Command { get; set; }
        public string? Source { get; set; }
        public string? Member { get; set; }
        public string? ResourceKey { get; set; }
        public string? DefaultText { get; set; }
        public double? Minimum { get; set; }
        public double? Maximum { get; set; }
        public double? NumericValue { get; set; }
        public bool? IsChecked { get; set; }
        public bool IsEnabled { get; set; } = true;
        public bool IsVisible { get; set; } = true;
        public double? MarginLeft { get; set; }
        public double? MarginTop { get; set; }
        public double? MarginRight { get; set; }
        public double? MarginBottom { get; set; }
        public double? Width { get; set; }
        public double? Height { get; set; }
        public double? CanvasLeft { get; set; }
        public double? CanvasTop { get; set; }
        public int? GridRow { get; set; }
        public int? GridColumn { get; set; }
        public int? GridRowSpan { get; set; }
        public int? GridColumnSpan { get; set; }
        public string? HorizontalAlignment { get; set; }
        public string? VerticalAlignment { get; set; }
        public string? ActiveComplexProperty { get; set; }
        public string? OwnerComplexProperty { get; set; }
        public List<ParsedElement> Children { get; } = [];

        public void SetProperty(string name, string value)
        {
            switch (name)
            {
                case "Name":
                    Name = value;
                    break;
                case "Text":
                    Text = value;
                    break;
                case "Content":
                    Content = value;
                    break;
                case "Header":
                    Header = value;
                    break;
                case "Title":
                    Title = value;
                    break;
                case "ToolTip":
                    ToolTip = value;
                    break;
                case "Orientation":
                    Orientation = value;
                    break;
                case "Path" or "Binding" or "ItemsSource":
                    BindingPath = value;
                    break;
                case "Command":
                    Command = value;
                    break;
                case "Source":
                    Source = value;
                    break;
                case "Member":
                    Member = value;
                    break;
                case "ResourceKey":
                    ResourceKey = value;
                    break;
                case "Default" or "FallbackValue":
                    DefaultText ??= value;
                    break;
                case "Minimum":
                    if (double.TryParse(value, NumberStyles.Float, CultureInfo.InvariantCulture, out var minVal)) Minimum = minVal;
                    break;
                case "Maximum":
                    if (double.TryParse(value, NumberStyles.Float, CultureInfo.InvariantCulture, out var maxVal)) Maximum = maxVal;
                    break;
                case "Value":
                    if (double.TryParse(value, NumberStyles.Float, CultureInfo.InvariantCulture, out var numVal)) NumericValue = numVal;
                    Text ??= value;
                    break;
                case "IsChecked":
                    if (bool.TryParse(value, out var chk)) IsChecked = chk;
                    break;
                case "IsEnabled":
                    if (bool.TryParse(value, out var en)) IsEnabled = en;
                    break;
                case "Visibility":
                    IsVisible = !string.Equals(value, "Collapsed", StringComparison.OrdinalIgnoreCase) &&
                                !string.Equals(value, "Hidden", StringComparison.OrdinalIgnoreCase);
                    break;
                case "Margin":
                    ParseThickness(value);
                    break;
                case "Width":
                    if (TryParseFiniteLength(value, out var w)) Width = w;
                    break;
                case "Height":
                    if (TryParseFiniteLength(value, out var h)) Height = h;
                    break;
                case "Left":
                    if (TryParseFiniteLength(value, out var cl)) CanvasLeft = cl;
                    break;
                case "Top":
                    if (TryParseFiniteLength(value, out var ct)) CanvasTop = ct;
                    break;
                case "Row":
                    if (int.TryParse(value.Trim(), NumberStyles.Integer, CultureInfo.InvariantCulture, out var gr) && gr >= 0) GridRow = gr;
                    break;
                case "Column":
                    if (int.TryParse(value.Trim(), NumberStyles.Integer, CultureInfo.InvariantCulture, out var gc) && gc >= 0) GridColumn = gc;
                    break;
                case "RowSpan":
                    if (int.TryParse(value.Trim(), NumberStyles.Integer, CultureInfo.InvariantCulture, out var grs) && grs >= 1) GridRowSpan = grs;
                    break;
                case "ColumnSpan":
                    if (int.TryParse(value.Trim(), NumberStyles.Integer, CultureInfo.InvariantCulture, out var gcs) && gcs >= 1) GridColumnSpan = gcs;
                    break;
                case "HorizontalAlignment":
                    HorizontalAlignment = value;
                    break;
                case "VerticalAlignment":
                    VerticalAlignment = value;
                    break;
            }
        }

        private static bool TryParseFiniteLength(string raw, out double value)
        {
            value = 0;
            var s = raw.Trim();
            if (string.Equals(s, "Auto", StringComparison.OrdinalIgnoreCase) ||
                string.Equals(s, "NaN", StringComparison.OrdinalIgnoreCase))
            {
                return false;
            }
            if (s.EndsWith("px", StringComparison.OrdinalIgnoreCase))
            {
                s = s[..^2].Trim();
            }
            return double.TryParse(s, NumberStyles.Float, CultureInfo.InvariantCulture, out value)
                && double.IsFinite(value);
        }

        private void ParseThickness(string raw)
        {
            var tokens = raw.Split([',', ' '], StringSplitOptions.RemoveEmptyEntries);
            if (tokens.Length == 1 && double.TryParse(tokens[0], NumberStyles.Float, CultureInfo.InvariantCulture, out var u))
            {
                MarginLeft = u;
                MarginTop = u;
                MarginRight = u;
                MarginBottom = u;
            }
            else if (tokens.Length == 2 &&
                double.TryParse(tokens[0], NumberStyles.Float, CultureInfo.InvariantCulture, out var lr) &&
                double.TryParse(tokens[1], NumberStyles.Float, CultureInfo.InvariantCulture, out var tb))
            {
                MarginLeft = lr;
                MarginTop = tb;
                MarginRight = lr;
                MarginBottom = tb;
            }
            else if (tokens.Length >= 4 &&
                double.TryParse(tokens[0], NumberStyles.Float, CultureInfo.InvariantCulture, out var l) &&
                double.TryParse(tokens[1], NumberStyles.Float, CultureInfo.InvariantCulture, out var t) &&
                double.TryParse(tokens[2], NumberStyles.Float, CultureInfo.InvariantCulture, out var r) &&
                double.TryParse(tokens[3], NumberStyles.Float, CultureInfo.InvariantCulture, out var b))
            {
                MarginLeft = l;
                MarginTop = t;
                MarginRight = r;
                MarginBottom = b;
            }
        }

        public void SetPropertyFallback(string name, string value)
        {
            switch (name)
            {
                case "Header":
                    Header ??= value;
                    break;
                case "Content":
                    Content ??= value;
                    break;
                case "Text":
                    Text ??= value;
                    break;
                case "ToolTip":
                    ToolTip ??= value;
                    break;
                case "Command":
                    Command ??= value;
                    break;
                case "Binding" or "ItemsSource" or "Path":
                    BindingPath ??= value;
                    break;
                default:
                    SetProperty(name, value);
                    break;
            }
        }

        public UiControl ToVirtualControl(Assembly? assembly = null)
        {
            var labelText = Header ?? Content ?? Text ?? Title ?? Command;
            if (TypeName == "TextBlock" && string.IsNullOrWhiteSpace(labelText))
            {
                var inlineText = CollectInlineText(this);
                if (!string.IsNullOrWhiteSpace(inlineText))
                {
                    labelText = inlineText;
                }
            }

            if (TypeName is "Button" or "ToggleButton" or "RepeatButton" or "MenuItem" or "Hyperlink" &&
                string.IsNullOrWhiteSpace(labelText))
            {
                labelText = ExtractDescendantText(this);
            }

            var hasChildMenuItems = TypeName is "MenuItem" &&
                Children.Any(c => c.TypeName is "MenuItem" or "Separator");
            UiControl control;
            if (TypeName is "MenuItem" &&
                !hasChildMenuItems &&
                ConnectionId is null &&
                string.IsNullOrWhiteSpace(labelText) &&
                string.IsNullOrWhiteSpace(Name) &&
                string.IsNullOrWhiteSpace(Command))
            {
                // Drop empty MenuItem stubs with no label, name, command, connection id, or submenu items
                control = new UiLabel { Text = string.Empty };
            }
            else if (hasChildMenuItems)
            {
                // Expand WPF submenu container into a UiToolbar so nested MenuItem leaves remain interactive
                var submenu = new UiToolbar { Text = labelText ?? HumanizeIdentifier(Name) };
                if (ConnectionId is not null || !string.IsNullOrWhiteSpace(Command))
                {
                    submenu.Children.Add(new UiButton
                    {
                        ConnectionId = ConnectionId,
                        ControlName = Name,
                        Text = labelText ?? HumanizeIdentifier(Name) ?? TypeName,
                        CommandPath = Command,
                        Enabled = IsEnabled,
                        Visible = IsVisible,
                    });
                }
                control = submenu;
            }
            else
            {
                control = TypeName switch
                {
                    "ToolBar" or "ToolBarTray" or "Menu" or "StatusBar" => new UiToolbar { Text = labelText },
                    "Button" or "ToggleButton" or "RepeatButton" or "MenuItem" or "Hyperlink" => new UiButton
                    {
                        Text = labelText ?? HumanizeIdentifier(Name) ?? TypeName,
                        CommandPath = Command,
                    },
                    "TextBlock" or "Label" or "Run" or "Span" or "Bold" or "Italic" or "Underline" =>
                        new UiLabel { Text = labelText ?? HumanizeIdentifier(Name) ?? string.Empty },
                    "TextBox" or "PasswordBox" => new UiTextBox
                    {
                        Text = HumanizeIdentifier(Name) ?? string.Empty,
                        Value = Text ?? BindingPath ?? string.Empty,
                    },
                    "CheckBox" or "RadioButton" => new UiCheckBox
                    {
                        Text = labelText ?? HumanizeIdentifier(Name) ?? string.Empty,
                        Checked = IsChecked == true,
                    },
                    "ComboBox" => BuildComboBoxControl(),
                    "Slider" => new UiSlider
                    {
                        Text = labelText ?? HumanizeIdentifier(Name),
                        Min = Minimum ?? 0,
                        Max = Maximum ?? 100,
                        NumericValue = NumericValue ?? (Minimum ?? 0),
                    },
                    "ProgressBar" => new UiProgressBar
                    {
                        Text = labelText,
                        Progress = (int)Math.Clamp(NumericValue ?? 0, 0, 100),
                    },
                    "Separator" => new UiDivider(),
                    "Image" => new UiImage
                    {
                        Text = HumanizeIdentifier(Name) ?? "Image",
                        ImageSrc = ResolveImageSourceDataUrl(Source, assembly),
                    },
                    "DataGrid" or "ListView" or "TreeView" or "ListBox" => BuildDataGridControl(assembly),
                    "TabControl" => BuildTabControl(assembly),
                    "GroupBox" => new UiGroup { Text = labelText ?? HumanizeIdentifier(Name) },
                    "Expander" => new UiExpander { Text = labelText ?? HumanizeIdentifier(Name) ?? "Details" },
                    "Grid" or "UniformGrid" or "WrapPanel" or "Canvas" => BuildGridOrCanvasControl(assembly),
                    "StackPanel" or "DockPanel" => new UiStack
                    {
                        Text = Title,
                        Orientation = string.Equals(Orientation, "Horizontal", StringComparison.OrdinalIgnoreCase)
                            ? "horizontal"
                            : "vertical",
                    },
                    _ => new UiPanel { Text = labelText },
                };
            }

            control.ConnectionId ??= ConnectionId;
            control.ControlName ??= Name;
            control.BindingPath ??= BindingPath ?? (LooksLikeBindingPath(Text) ? Text : null);
            control.Tooltip = ToolTip;
            control.Enabled = IsEnabled;
            control.Visible = IsVisible;
            control.LayoutWidth ??= Width;
            control.LayoutHeight ??= Height;
            control.GridRow ??= GridRow;
            control.GridCol ??= GridColumn;
            control.GridRowSpan ??= GridRowSpan;
            control.GridColSpan ??= GridColumnSpan;

            if (control is not UiTabs && control is not UiDataGrid && control is not UiComboBox &&
                control is not UiButton && control is not UiGrid && TypeName != "TextBlock")
            {
                foreach (var child in Children)
                {
                    if (IsMetadataElement(child.TypeName)) continue;
                    var mappedChild = child.ToVirtualControl(assembly);
                    if (mappedChild is UiLabel lbl &&
                        string.IsNullOrWhiteSpace(lbl.Text) &&
                        string.IsNullOrWhiteSpace(lbl.BindingPath))
                    {
                        continue;
                    }
                    if (HasRenderableContent(mappedChild) || mappedChild.Children.Count > 0)
                    {
                        if (control is UiToolbar && mappedChild is UiToolbar nestedToolbar)
                        {
                            control.Children.AddRange(nestedToolbar.Children);
                        }
                        else
                        {
                            control.Children.Add(mappedChild);
                        }
                    }
                }
            }

            // Flatten transparent single-child wrapper panels
            if (control.GetType() == typeof(UiPanel) &&
                string.IsNullOrWhiteSpace(control.Text) &&
                control.Children.Count == 1)
            {
                var inner = control.Children[0];
                if (!control.Enabled) inner.Enabled = false;
                if (!control.Visible) inner.Visible = false;
                inner.LayoutWidth ??= control.LayoutWidth;
                inner.LayoutHeight ??= control.LayoutHeight;
                inner.LayoutX ??= control.LayoutX;
                inner.LayoutY ??= control.LayoutY;
                inner.GridRow ??= control.GridRow;
                inner.GridCol ??= control.GridCol;
                inner.GridRowSpan ??= control.GridRowSpan;
                inner.GridColSpan ??= control.GridColSpan;
                if (string.IsNullOrWhiteSpace(inner.Tooltip) && !string.IsNullOrWhiteSpace(control.Tooltip))
                {
                    inner.Tooltip = control.Tooltip;
                }
                return inner;
            }

            return control;
        }

        private UiGrid BuildGridOrCanvasControl(Assembly? assembly)
        {
            var grid = new UiGrid { Text = Title };
            var mappedPairs = new List<(ParsedElement Source, UiControl Control)>();
            foreach (var child in Children)
            {
                if (IsMetadataElement(child.TypeName)) continue;
                var mappedChild = child.ToVirtualControl(assembly);
                if (mappedChild is UiLabel lbl &&
                    string.IsNullOrWhiteSpace(lbl.Text) &&
                    string.IsNullOrWhiteSpace(lbl.BindingPath))
                {
                    continue;
                }
                if (HasRenderableContent(mappedChild) || mappedChild.Children.Count > 0)
                {
                    mappedPairs.Add((child, mappedChild));
                    grid.Children.Add(mappedChild);
                }
            }

            if (mappedPairs.Count == 0)
            {
                return grid;
            }

            var rowDefCount = CountDefinitionElements(this, "RowDefinition");
            var colDefCount = CountDefinitionElements(this, "ColumnDefinition");
            var maxGridRow = mappedPairs.Max(p => p.Source.GridRow ?? 0);
            var maxGridCol = mappedPairs.Max(p => p.Source.GridColumn ?? 0);
            var marginPositionedCount = mappedPairs.Count(p =>
                p.Source.MarginLeft.GetValueOrDefault() > 0 ||
                p.Source.MarginTop.GetValueOrDefault() > 0 ||
                p.Source.CanvasLeft.HasValue ||
                p.Source.CanvasTop.HasValue);

            var isCanvasLayout = string.Equals(TypeName, "Canvas", StringComparison.Ordinal) ||
                (string.Equals(TypeName, "Grid", StringComparison.Ordinal) &&
                 rowDefCount <= 1 &&
                 colDefCount <= 1 &&
                 maxGridRow == 0 &&
                 maxGridCol == 0 &&
                 marginPositionedCount >= 4);

            if (isCanvasLayout)
            {
                grid.LayoutMode = "canvas";
                var maxRight = 0.0;
                var maxBottom = 0.0;
                foreach (var (src, ctrl) in mappedPairs)
                {
                    var x = string.Equals(TypeName, "Canvas", StringComparison.Ordinal)
                        ? (src.CanvasLeft ?? src.MarginLeft ?? 0)
                        : (src.MarginLeft ?? 0);
                    var y = string.Equals(TypeName, "Canvas", StringComparison.Ordinal)
                        ? (src.CanvasTop ?? src.MarginTop ?? 0)
                        : (src.MarginTop ?? 0);
                    var clampedX = Math.Max(0, x);
                    var clampedY = Math.Max(0, y);
                    ctrl.LayoutX = clampedX;
                    ctrl.LayoutY = clampedY;

                    var estW = ctrl.LayoutWidth ?? EstimateControlWidth(ctrl);
                    var estH = ctrl.LayoutHeight ?? EstimateControlHeight(ctrl);
                    maxRight = Math.Max(maxRight, clampedX + estW);
                    maxBottom = Math.Max(maxBottom, clampedY + estH);
                }
                grid.CanvasWidth = Width is > 0 ? Width : Math.Max(480, Math.Ceiling(maxRight + 24));
                grid.CanvasHeight = Height is > 0 ? Height : Math.Max(240, Math.Ceiling(maxBottom + 24));
                return grid;
            }

            if (string.Equals(TypeName, "Grid", StringComparison.Ordinal))
            {
                var explicitCols = Math.Max(colDefCount, maxGridCol + 1);
                if (explicitCols >= 2 && explicitCols <= 12 && (colDefCount >= 2 || maxGridCol > 0 || maxGridRow > 0))
                {
                    grid.LayoutMode = "grid";
                    grid.GridColumns = explicitCols;
                }
            }

            return grid;
        }

        private static int CountDefinitionElements(ParsedElement root, string defTypeName)
        {
            var count = 0;
            foreach (var child in root.Children)
            {
                if (string.Equals(child.TypeName, defTypeName, StringComparison.Ordinal))
                {
                    count++;
                }
                else if (child.OwnerComplexProperty is "RowDefinitions" or "ColumnDefinitions")
                {
                    count += CountDefinitionElements(child, defTypeName);
                }
            }
            return count;
        }

        private static double EstimateControlWidth(UiControl ctrl) => ctrl switch
        {
            UiButton => 120,
            UiComboBox => 140,
            UiProgressBar => 220,
            UiDataGrid => 360,
            _ => 180,
        };

        private static double EstimateControlHeight(UiControl ctrl) => ctrl switch
        {
            UiDataGrid => 200,
            UiGrid or UiPanel or UiStack => 120,
            _ => 34,
        };

        private UiComboBox BuildComboBoxControl()
        {
            var cb = new UiComboBox { Text = HumanizeIdentifier(Name) };
            foreach (var child in Children)
            {
                if (child.TypeName is "ComboBoxItem" or "ListBoxItem")
                {
                    var itemText = child.Content ?? child.Text ?? child.Header ?? child.Name;
                    if (!string.IsNullOrWhiteSpace(itemText))
                    {
                        cb.Options.Add(itemText);
                    }
                }
            }
            cb.Value = Text ?? cb.Options.FirstOrDefault() ?? string.Empty;
            return cb;
        }

        private UiTabs BuildTabControl(Assembly? assembly)
        {
            var tabs = new UiTabs();
            foreach (var child in Children)
            {
                if (child.TypeName == "TabItem")
                {
                    var page = new UiPanel
                    {
                        ConnectionId = child.ConnectionId,
                        ControlName = child.Name,
                        Text = child.Header ?? HumanizeIdentifier(child.Name) ?? $"Tab {tabs.Children.Count + 1}",
                        Enabled = child.IsEnabled,
                        Visible = child.IsVisible,
                    };
                    foreach (var inner in child.Children)
                    {
                        if (!IsMetadataElement(inner.TypeName))
                        {
                            var mapped = inner.ToVirtualControl(assembly);
                            if (mapped is UiLabel lbl &&
                                string.IsNullOrWhiteSpace(lbl.Text) &&
                                string.IsNullOrWhiteSpace(lbl.BindingPath))
                            {
                                continue;
                            }
                            if (HasRenderableContent(mapped) || mapped.Children.Count > 0)
                            {
                                page.Children.Add(mapped);
                            }
                        }
                    }
                    tabs.Children.Add(page);
                }
            }
            return tabs;
        }

        private UiDataGrid BuildDataGridControl(Assembly? assembly)
        {
            _ = assembly;
            var dg = new UiDataGrid();
            CollectColumnHeaders(this, dg.Columns);
            if (dg.Columns.Count == 0)
            {
                dg.Columns.Add(HumanizeColumnName(Header ?? Name) ?? HumanizeIdentifier(TypeName) ?? "Items");
            }
            return dg;
        }

        private static string? ResolveImageSourceDataUrl(string? rawSource, Assembly? assembly)
        {
            if (string.IsNullOrWhiteSpace(rawSource)) return null;
            try
            {
                var candidate = rawSource.Trim();
                if (!candidate.Contains("://", StringComparison.Ordinal) &&
                    !candidate.Contains(";component/", StringComparison.OrdinalIgnoreCase) &&
                    assembly?.GetName().Name is { Length: > 0 } asmName)
                {
                    candidate = $"pack://application:,,,/{asmName};component/{candidate.TrimStart('/')}";
                }
                if (Uri.TryCreate(candidate, UriKind.RelativeOrAbsolute, out var uri))
                {
                    return new Media.Imaging.BitmapImage(uri).ToDataUrl();
                }
            }
            catch
            {
                // Ignore unresolvable image source URIs during static hydration
            }
            return null;
        }

        private static readonly string[] FallbackColumnHeaders =
            ["Select", "Status", "Value", "Target", "Mode", "Action", "Color", "Fade", "Enabled", "Group", "Channel", "Notes"];

        private static void CollectColumnHeaders(ParsedElement root, List<string> cols)
        {
            foreach (var child in root.Children)
            {
                if (child.TypeName.Contains("Column", StringComparison.Ordinal) &&
                    child.TypeName != "ColumnDefinition")
                {
                    var raw = child.Header ?? child.Content ?? child.BindingPath ?? child.Text ?? child.Name
                        ?? FindFirstColumnCue(child);
                    var clean = HumanizeColumnName(raw);
                    if (string.IsNullOrWhiteSpace(clean))
                    {
                        clean = FallbackColumnHeaders.FirstOrDefault(h => !cols.Contains(h, StringComparer.OrdinalIgnoreCase))
                            ?? $"Field {cols.Count + 1}";
                    }
                    cols.Add(clean);
                }
                else
                {
                    CollectColumnHeaders(child, cols);
                }
            }
        }

        private static string? FindFirstColumnCue(ParsedElement el)
        {
            foreach (var child in el.Children)
            {
                var cue = child.Header ?? child.Content ?? child.BindingPath ?? child.Text ?? child.Name;
                if (!string.IsNullOrWhiteSpace(cue))
                {
                    return cue;
                }
                var nested = FindFirstColumnCue(child);
                if (!string.IsNullOrWhiteSpace(nested))
                {
                    return nested;
                }
            }
            return null;
        }

        internal static string? ExtractDescendantText(ParsedElement el)
        {
            foreach (var child in el.Children)
            {
                if (child.TypeName is "TextBlock" or "Label" or "Run" or "Span" or "Bold" or "Italic" or "Underline" or "AccessText")
                {
                    var t = child.Header ?? child.Content ?? child.Text ?? child.Title;
                    if (string.IsNullOrWhiteSpace(t)) t = CollectInlineText(child);
                    if (!string.IsNullOrWhiteSpace(t)) return t;
                }
                var nested = ExtractDescendantText(child);
                if (!string.IsNullOrWhiteSpace(nested)) return nested;
            }
            return null;
        }

        private static bool LooksLikeBindingPath(string? value)
        {
            if (string.IsNullOrWhiteSpace(value) || value.Contains(' ')) return false;
            return value.Contains('.', StringComparison.Ordinal) ||
                   value is "StatusMessage" or "Message" or "Company" or "AppName" or "Version" or "Copyright" or "Value";
        }

        private static string? HumanizeColumnName(string? raw)
        {
            if (string.IsNullOrWhiteSpace(raw)) return null;
            return raw switch
            {
                "StateFlag" => "State",
                "GroupNumberText" => "Group",
                "Group.Description" => "Group Description",
                "Item.DisplayName" => "Item",
                "ColorValue" => "Color",
                "CmdHour" => "Hour",
                "CmdMinute" => "Minute",
                "treeViewGroups" => "Groups",
                "treeViewDeviceItems" => "ECG Devices",
                "treeViewItems" => "Scene Items",
                "treeViewMembers" => "Template Members",
                _ => HumanizeIdentifier(raw.Replace('.', ' ')) ?? raw,
            };
        }

        private static readonly string[] ControlPrefixes =
        [
            "toolStripButton",
            "toolStripMenuItem",
            "toolStrip",
            "treeView",
            "button",
            "slider",
            "combo",
            "check",
            "label",
            "text",
            "btn",
            "mnu",
            "cmb",
            "chk",
            "lbl",
            "txt",
            "val",
            "cb",
        ];

        private static string? HumanizeIdentifier(string? raw)
        {
            if (string.IsNullOrWhiteSpace(raw)) return null;
            var s = raw.Trim();

            if (s.Equals("textBox", StringComparison.OrdinalIgnoreCase)) return "Value";
            if (s.Equals("valueSlider", StringComparison.OrdinalIgnoreCase)) return "Value";
            if (s.Equals("toolStripButtonSceneExec", StringComparison.OrdinalIgnoreCase)) return "Execute Scene";

            foreach (var prefix in ControlPrefixes)
            {
                if (s.Length > prefix.Length &&
                    s.StartsWith(prefix, StringComparison.OrdinalIgnoreCase) &&
                    char.IsUpper(s[prefix.Length]))
                {
                    s = s[prefix.Length..];
                    break;
                }
            }

            if (s.EndsWith("Selector", StringComparison.OrdinalIgnoreCase) && s.Length > "Selector".Length)
            {
                s = s[..^"Selector".Length];
            }
            if (s.EndsWith("Items", StringComparison.OrdinalIgnoreCase) && s.Length > "Items".Length)
            {
                s = s[..^"Items".Length];
            }

            // Split CamelCase / PascalCase and underscores
            var sb = new StringBuilder(s.Length + 8);
            for (var i = 0; i < s.Length; i++)
            {
                var c = s[i];
                if (c is '_' or '-')
                {
                    sb.Append(' ');
                    continue;
                }
                if (i > 0 && char.IsUpper(c) && (char.IsLower(s[i - 1]) || (i + 1 < s.Length && char.IsLower(s[i + 1]))))
                {
                    sb.Append(' ');
                }
                sb.Append(c);
            }

            var words = sb.ToString().Split(' ', StringSplitOptions.RemoveEmptyEntries);
            for (var i = 0; i < words.Length; i++)
            {
                var w = words[i];
                words[i] = w.ToUpperInvariant() switch
                {
                    "ECG" => "ECG",
                    "KNX" => "KNX",
                    "RGBW" => "RGBW",
                    "DALI" => "DALI",
                    "TPL" => "Template",
                    "EXEC" => "Execute",
                    "ADR" => "Address",
                    "SAT" => "Saturation",
                    "CMD" => "Command",
                    "OK" => "OK",
                    _ => char.ToUpperInvariant(w[0]) + w[1..],
                };
            }

            return words.Length > 0 ? string.Join(' ', words) : null;
        }

        private static string CollectInlineText(ParsedElement el)
        {
            var sb = new StringBuilder();
            foreach (var child in el.Children)
            {
                if (child.TypeName is "Run" or "Span" or "Bold" or "Italic" or "Underline" or "TextBlock")
                {
                    var t = child.Text ?? child.Content ?? CollectInlineText(child);
                    if (!string.IsNullOrWhiteSpace(t))
                    {
                        if (sb.Length > 0) sb.Append(' ');
                        sb.Append(t);
                    }
                }
            }
            return sb.ToString();
        }

        private static bool IsMetadataElement(string typeName)
            => typeName is "RowDefinition" or "ColumnDefinition" or "Style" or "Trigger" or
                "DataTrigger" or "Setter" or "DataTemplate" or "ControlTemplate" or
                "ResourceDictionary" or "SolidColorBrush" or "LinearGradientBrush";
    }
}
