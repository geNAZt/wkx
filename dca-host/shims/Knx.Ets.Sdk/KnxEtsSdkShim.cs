using System.Collections.Specialized;
using System.ComponentModel;
using System.Globalization;
using Knx.Ets.Common.Types;
using Wkx.EtsShim;

namespace Knx.Ets.Sdk
{
    public static class ShimTrace
    {
        private static readonly object Sync = new();
        private static readonly List<string> Entries = [];
        private static readonly HashSet<string> Seen = new(StringComparer.Ordinal);
        public static bool Enabled { get; set; }

        public static void Clear()
        {
            lock (Sync)
            {
                Entries.Clear();
                Seen.Clear();
            }
        }

        public static void Record(string entry)
        {
            if (!Enabled) return;
            lock (Sync)
            {
                if (Entries.Count >= 200) return;
                if (Seen.Add(entry))
                {
                    Entries.Add(entry);
                }
            }
        }

        public static int Count
        {
            get
            {
                lock (Sync) return Entries.Count;
            }
        }

        public static List<string> Drain()
        {
            lock (Sync)
            {
                var copy = new List<string>(Entries);
                Entries.Clear();
                Seen.Clear();
                return copy;
            }
        }
    }

    public class Root
    {
        public static Root Shared { get; } = new();

        private CultureInfo _productLanguage = CultureInfo.GetCultureInfo("en-US");
        private CultureInfo _userInterfaceLanguage = CultureInfo.GetCultureInfo("en-US");

        public CultureInfo ProductLanguage
        {
            get { ShimTrace.Record($"Root.ProductLanguage => '{_productLanguage.Name}'"); return _productLanguage; }
            set => _productLanguage = value;
        }

        public CultureInfo UserInterfaceLanguage
        {
            get { ShimTrace.Record($"Root.UserInterfaceLanguage => '{_userInterfaceLanguage.Name}'"); return _userInterfaceLanguage; }
            set => _userInterfaceLanguage = value;
        }

        public Version Version { get; set; } = new(5, 7, 554, 37315);
        public Version EtsVersion { get; set; } = new(5, 7, 554, 37315);

        public bool IsConnectionAvailable(Project.Device device)
        {
            var ok = Network.DeviceManagement.ActiveBus is not null && device.HasIndividualAddress;
            ShimTrace.Record($"Root.IsConnectionAvailable({device.TypedIndividualAddress}) => {ok}");
            return ok;
        }

        public bool IsConnectionAvailable(Project.Line line)
        {
            var ok = Network.DeviceManagement.ActiveBus is not null && line is not null;
            ShimTrace.Record($"Root.IsConnectionAvailable(Line:{line?.Name}) => {ok}");
            return ok;
        }

        public Network.DeviceManagement CreateDeviceManagement(Project.Device device)
            => CreateDeviceManagement(device, true);

        public Network.DeviceManagement CreateDeviceManagement(Project.Device device, bool connectionless)
        {
            _ = connectionless;
            ShimTrace.Record($"Root.CreateDeviceManagement({device.TypedIndividualAddress})");
            return new Network.DeviceManagement(device);
        }

        public Network.NetworkManagement CreateNetworkManagement()
            => new();

        public Network.NetworkManagement CreateNetworkManagement(Project.Device device)
            => new(device);

        public Network.NetworkManagement CreateNetworkManagement(Project.Line line)
            => new(line);

        public Network.NetworkManagement CreateNetworkManagement(Project.Project project)
            => new(project);
    }

    public abstract class DomObject : INotifyPropertyChanged
    {
        private string _id = string.Empty;
        private string _name = string.Empty;
        private DomObject? _parent;
        private Root _root = Root.Shared;

        public Root Root
        {
            get { ShimTrace.Record($"{GetType().Name}.Root"); return _root; }
            set => _root = value;
        }

        public string Id
        {
            get { ShimTrace.Record($"{GetType().Name}.Id => '{_id}'"); return _id; }
            set => _id = value;
        }

        public virtual string Name
        {
            get { ShimTrace.Record($"{GetType().Name}.Name => '{_name}'"); return _name; }
            set => _name = value;
        }

        public DomObject? Parent
        {
            get { ShimTrace.Record($"{GetType().Name}.Parent => {_parent?.GetType().Name ?? "null"}"); return _parent; }
            set => _parent = value;
        }

        public event PropertyChangedEventHandler? PropertyChanged;

        protected void OnPropertyChanged(string propertyName)
            => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(propertyName));
    }

    public abstract class ProjectRelatedObject : DomObject
    {
        private Project.Project? _project;

        public Project.Project? Project
        {
            get { ShimTrace.Record($"{GetType().Name}.Project => {_project?.Id ?? "null"}"); return _project; }
            set => _project = value;
        }

        public Project.Project? ParentProject
        {
            get { ShimTrace.Record($"{GetType().Name}.ParentProject => {_project?.Id ?? "null"}"); return _project; }
            set => _project = value;
        }
    }

    public class DomCollectionBase : List<DomObject>;

    public interface IDcaHost
    {
        string DeviceId { get; }
        string AppId { get; }
        Task<byte[]?> ReadBinaryDataAsync(string name, CancellationToken ct = default);
        Task WriteBinaryDataAsync(string name, byte[] data, CancellationToken ct = default);
    }

    public interface IBusConnection
    {
        Task<byte[]> ReadPropertyAsync(byte objectIndex, byte propertyId, ushort startIndex = 1, byte count = 1, CancellationToken ct = default);
        Task<byte[]> WritePropertyAsync(byte objectIndex, byte propertyId, byte[] data, ushort startIndex = 1, byte count = 1, CancellationToken ct = default);
        Task<byte[]> ReadMemoryAsync(ushort address, int length, CancellationToken ct = default);
        Task<bool> WriteMemoryAsync(ushort address, byte[] data, CancellationToken ct = default);
    }

    public sealed record Parameter(string ParamRefId, string Name, string Value);
    public sealed record ComObject(string ComObjectRefId, uint Number, string Text);
    public sealed record GroupAddressRef(string Id, GroupAddress Address, string Name);
    public sealed record BinaryDataEntry(string Name, byte[] Data);

    public sealed class Device(string id, IndividualAddress address, string name)
    {
        public string Id { get; } = id;
        public IndividualAddress IndividualAddress { get; } = address;
        public string Name { get; } = name;
        public List<Parameter> Parameters { get; } = [];
        public List<ComObject> ComObjects { get; } = [];
        public List<GroupAddressRef> GroupAddresses { get; } = [];
        public List<BinaryDataEntry> BinaryData { get; } = [];
    }

    public sealed class EtsApplication(IServiceProvider serviceProvider)
    {
        private readonly IServiceProvider _serviceProvider = serviceProvider;
        private readonly List<Project.Project> _projects = [];

        public IServiceProvider ServiceProvider
        {
            get { ShimTrace.Record("EtsApplication.ServiceProvider"); return _serviceProvider; }
        }

        public List<Project.Project> Projects
        {
            get { ShimTrace.Record($"EtsApplication.Projects (count={_projects.Count})"); return _projects; }
        }
    }

    public sealed class DcaServiceProvider(DcaDeviceContext context) : IServiceProvider
    {
        public DcaDeviceContext DeviceContext { get; } = context;
        public List<string> RequestedServiceTypes { get; } = [];

        public object? GetService(Type serviceType)
        {
            if (serviceType.FullName is not null && !RequestedServiceTypes.Contains(serviceType.FullName))
            {
                RequestedServiceTypes.Add(serviceType.FullName);
            }
            if (serviceType == typeof(DcaDeviceContext))
            {
                ShimTrace.Record($"DcaServiceProvider.GetService({serviceType.FullName}) => DcaDeviceContext");
                return DeviceContext;
            }
            if (serviceType == typeof(IDcaHost))
            {
                ShimTrace.Record($"DcaServiceProvider.GetService({serviceType.FullName}) => DcaContext");
                return new DcaContext(DeviceContext);
            }
            if (serviceType == typeof(IBusConnection))
            {
                ShimTrace.Record($"DcaServiceProvider.GetService({serviceType.FullName}) => BusBridge");
                return new BusBridge(DeviceContext.Bus);
            }
            ShimTrace.Record($"DcaServiceProvider.GetService({serviceType.FullName}) => null");
            return null;
        }
    }

    public sealed class DcaContext(DcaDeviceContext inner) : IDcaHost
    {
        public string DeviceId => inner.DeviceId;
        public string AppId => inner.AppId;
        public IBusConnection Bus { get; } = new BusBridge(inner.Bus);

        public Task<byte[]?> ReadBinaryDataAsync(string name, CancellationToken ct = default)
            => inner.ReadBinaryDataAsync(name, ct);

        public Task WriteBinaryDataAsync(string name, byte[] data, CancellationToken ct = default)
            => inner.WriteBinaryDataAsync(name, data, ct);
    }

    internal sealed class BusBridge(FalconBusShim shim) : IBusConnection
    {
        public async Task<byte[]> ReadPropertyAsync(byte objectIndex, byte propertyId, ushort startIndex = 1, byte count = 1, CancellationToken ct = default)
        {
            var resp = await shim.ReadPropertyAsync(objectIndex, propertyId, startIndex, count, ct);
            return Convert.FromHexString(resp.DataHex);
        }

        public async Task<byte[]> WritePropertyAsync(byte objectIndex, byte propertyId, byte[] data, ushort startIndex = 1, byte count = 1, CancellationToken ct = default)
        {
            var resp = await shim.WritePropertyAsync(objectIndex, propertyId, data, startIndex, count, ct);
            return Convert.FromHexString(resp.DataHex);
        }

        public async Task<byte[]> ReadMemoryAsync(ushort address, int length, CancellationToken ct = default)
        {
            var resp = await shim.ReadMemoryAsync(address, length, ct);
            return Convert.FromHexString(resp.DataHex);
        }

        public async Task<bool> WriteMemoryAsync(ushort address, byte[] data, CancellationToken ct = default)
        {
            var resp = await shim.WriteMemoryVerifiedAsync(address, data, ct);
            return resp.Verified;
        }
    }

    public class RefCollection : Project.DomObjectCollection<DomObject>
    {
        public DomObject? this[string refId]
        {
            get
            {
                ShimTrace.Record($"RefCollection['{refId}'] (count={Count})");
                return this.FirstOrDefault(p =>
                    string.Equals(p.Id, refId, StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(p.Name, refId, StringComparison.OrdinalIgnoreCase));
            }
        }
    }
}

namespace Knx.Ets.Sdk.Project
{
    public sealed class ProjectInfo
    {
        public string Name { get; set; } = string.Empty;
        public string Comment { get; set; } = string.Empty;
    }

    public class ApplicationProgram : DomObject
    {
        private string _applicationProgramId = string.Empty;
        private int _applicationNumber;
        private int _applicationVersion;
        private int _manufacturerId;
        private string _manufacturer = string.Empty;

        public string ApplicationProgramId
        {
            get { ShimTrace.Record($"ApplicationProgram.ApplicationProgramId => '{_applicationProgramId}'"); return _applicationProgramId; }
            set => _applicationProgramId = value;
        }

        public int ApplicationNumber
        {
            get { ShimTrace.Record($"ApplicationProgram.ApplicationNumber => {_applicationNumber}"); return _applicationNumber; }
            set => _applicationNumber = value;
        }

        public int ApplicationVersion
        {
            get { ShimTrace.Record($"ApplicationProgram.ApplicationVersion => {_applicationVersion}"); return _applicationVersion; }
            set => _applicationVersion = value;
        }

        public int ManufacturerId
        {
            get { ShimTrace.Record($"ApplicationProgram.ManufacturerId => {_manufacturerId}"); return _manufacturerId; }
            set => _manufacturerId = value;
        }

        public string Manufacturer
        {
            get { ShimTrace.Record($"ApplicationProgram.Manufacturer => '{_manufacturer}'"); return _manufacturer; }
            set => _manufacturer = value;
        }
    }

    public class Hardware2Program : DomObject
    {
        private string _mediumType = "TP";
        private ApplicationProgram? _applicationProgram;

        public string MediumType
        {
            get { ShimTrace.Record($"Hardware2Program.MediumType => '{_mediumType}'"); return _mediumType; }
            set => _mediumType = value;
        }

        public ApplicationProgram? ApplicationProgram
        {
            get { ShimTrace.Record($"Hardware2Program.ApplicationProgram => {_applicationProgram?.Id ?? "null"}"); return _applicationProgram; }
            set => _applicationProgram = value;
        }
    }

    public class Product : DomObject
    {
        private string _orderNumber = string.Empty;

        public string OrderNumber
        {
            get { ShimTrace.Record($"Product.OrderNumber => '{_orderNumber}'"); return _orderNumber; }
            set => _orderNumber = value;
        }
    }

    public class Device : ProjectRelatedObject
    {
        private Knx.Ets.Common.Types.IndividualAddress _individualAddress;
        private string _applicationProgramId = string.Empty;
        private string _hardware2ProgramId = string.Empty;
        private ApplicationProgram? _applicationProgram;
        private Hardware2Program? _hardware2Program;
        private Knx.Ets.Sdk.Product.Product? _product;
        private readonly List<Parameter> _parameters = [];
        private readonly ParameterInstanceRefCollection _parameterInstanceRefs = [];
        private readonly ModuleInstanceCollection _moduleInstances = [];
        private readonly List<ComObject> _comObjects = [];
        private readonly ComObjectInstanceRefCollection _comObjectInstanceRefs = [];
        private readonly Dictionary<string, byte[]> _binaryData = new(StringComparer.OrdinalIgnoreCase);
        private readonly DeviceBinaryDataCollection _binaryDatas = [];

        internal Knx.Ets.Common.Types.IndividualAddress TypedIndividualAddress => _individualAddress;

        public ushort? IndividualAddress
        {
            get
            {
                ushort? raw = _individualAddress.RawAddress == 0 ? null : _individualAddress.RawAddress;
                ShimTrace.Record($"Device.IndividualAddress => {_individualAddress}");
                return raw;
            }
            set => _individualAddress = value.HasValue
                ? Knx.Ets.Common.Types.IndividualAddress.FromUInt16(value.Value)
                : default;
        }

        public string IndividualAddressString
        {
            get
            {
                var s = _individualAddress.ToString();
                ShimTrace.Record($"Device.IndividualAddressString => '{s}'");
                return s;
            }
        }

        public bool HasIndividualAddress
        {
            get
            {
                var hasPa = _individualAddress.RawAddress != 0;
                ShimTrace.Record($"Device.HasIndividualAddress => {hasPa}");
                return hasPa;
            }
        }

        public string ApplicationProgramId
        {
            get { ShimTrace.Record($"Device.ApplicationProgramId => '{_applicationProgramId}'"); return _applicationProgramId; }
            set => _applicationProgramId = value;
        }

        public string Hardware2ProgramId
        {
            get { ShimTrace.Record($"Device.Hardware2ProgramId => '{_hardware2ProgramId}'"); return _hardware2ProgramId; }
            set => _hardware2ProgramId = value;
        }

        public ApplicationProgram? ApplicationProgram
        {
            get { ShimTrace.Record($"Device.ApplicationProgram => {_applicationProgram?.ApplicationProgramId ?? "null"}"); return _applicationProgram; }
            set => _applicationProgram = value;
        }

        public Hardware2Program? Hardware2Program
        {
            get { ShimTrace.Record($"Device.Hardware2Program => {_hardware2Program?.Id ?? "null"}"); return _hardware2Program; }
            set => _hardware2Program = value;
        }

        public Knx.Ets.Sdk.Product.Product? Product
        {
            get { ShimTrace.Record($"Device.Product => {_product?.OrderNumber ?? "null"}"); return _product; }
            set => _product = value;
        }

        public List<Parameter> Parameters
        {
            get { ShimTrace.Record($"Device.Parameters (count={_parameters.Count})"); return _parameters; }
        }

        public ParameterInstanceRefCollection ParameterInstanceRefs
        {
            get { ShimTrace.Record($"Device.ParameterInstanceRefs (count={_parameterInstanceRefs.Count})"); return _parameterInstanceRefs; }
        }

        public ModuleInstanceCollection ModuleInstances
        {
            get { ShimTrace.Record($"Device.ModuleInstances (count={_moduleInstances.Count})"); return _moduleInstances; }
        }

        public List<ComObject> ComObjects
        {
            get { ShimTrace.Record($"Device.ComObjects (count={_comObjects.Count})"); return _comObjects; }
        }

        public ComObjectInstanceRefCollection ComObjectInstanceRefs
        {
            get { ShimTrace.Record($"Device.ComObjectInstanceRefs (count={_comObjectInstanceRefs.Count})"); return _comObjectInstanceRefs; }
        }

        public Dictionary<string, byte[]> BinaryData
        {
            get { ShimTrace.Record($"Device.BinaryData (count={_binaryData.Count})"); return _binaryData; }
        }

        public DeviceBinaryDataCollection BinaryDatas
        {
            get { ShimTrace.Record($"Device.BinaryDatas (count={_binaryDatas.Count})"); return _binaryDatas; }
        }

        public ushort ReadMaxApduLength
        {
            get { ShimTrace.Record("Device.ReadMaxApduLength => 55"); return 55; }
        }

        public ushort WriteMaxApduLength
        {
            get { ShimTrace.Record("Device.WriteMaxApduLength => 55"); return 55; }
        }
    }

    public class DeviceBinaryData : DomObject
    {
        private byte[] _data = [];

        public Action<string, byte[]>? OnDataChanged { get; set; }

        public byte[] Data
        {
            get { ShimTrace.Record($"DeviceBinaryData['{Name}'].Data (len={_data.Length})"); return _data; }
            set
            {
                _data = value ?? [];
                if (_data.Length > 0)
                {
                    var key = string.IsNullOrWhiteSpace(Name) ? Id : Name;
                    if (!string.IsNullOrWhiteSpace(key))
                    {
                        OnDataChanged?.Invoke(key, _data);
                    }
                }
            }
        }
    }

    public class DeviceBinaryDataCollection : DomObjectCollection<DeviceBinaryData>
    {
        public Action<string, byte[]>? OnDataChanged { get; set; }

        public new void Add(DeviceBinaryData item)
        {
            item.OnDataChanged ??= OnDataChanged;
            base.Add(item);
            if (item.Data.Length > 0)
            {
                var key = string.IsNullOrWhiteSpace(item.Name) ? item.Id : item.Name;
                if (!string.IsNullOrWhiteSpace(key))
                {
                    OnDataChanged?.Invoke(key, item.Data);
                }
            }
        }

        public DeviceBinaryData Add(string name)
        {
            ShimTrace.Record($"DeviceBinaryDataCollection.Add('{name}')");
            var existing = this[name];
            if (existing is not null)
            {
                return existing;
            }
            var item = new DeviceBinaryData
            {
                Id = name,
                Name = name,
                OnDataChanged = OnDataChanged,
            };
            Add(item);
            return item;
        }

        public DeviceBinaryData Add(string name, byte[] data)
        {
            var item = Add(name);
            item.Data = data ?? [];
            return item;
        }

        public void Delete(DeviceBinaryData? item)
        {
            ShimTrace.Record($"DeviceBinaryDataCollection.Delete('{item?.Name ?? item?.Id}')");
            if (item is not null) base.Remove(item);
        }

        public void Delete(string name)
        {
            var existing = this[name];
            if (existing is not null) Delete(existing);
        }

        public DeviceBinaryData? this[string name]
        {
            get
            {
                ShimTrace.Record($"DeviceBinaryDataCollection['{name}'] (count={Count})");
                return this.FirstOrDefault(b => string.Equals(b.Name, name, StringComparison.OrdinalIgnoreCase) || string.Equals(b.Id, name, StringComparison.OrdinalIgnoreCase));
            }
        }
    }

    public class Parameter : DomObject
    {
        public string Value { get; set; } = string.Empty;
    }

    public class ParameterInstanceRef : DomObject
    {
        private object? _value = string.Empty;

        public string RefId { get; set; } = string.Empty;

        public Action<string, string>? ValueChangedCallback { get; set; }

        public object? Value
        {
            get { ShimTrace.Record($"ParameterInstanceRef.Value => '{_value}'"); return _value; }
            set
            {
                if (Equals(_value, value)) return;
                _value = value;
                var strVal = value?.ToString() ?? string.Empty;
                if (ParameterRef is not null)
                {
                    ParameterRef.Value = strVal;
                    if (ParameterRef.Parameter is not null)
                    {
                        ParameterRef.Parameter.Value = strVal;
                    }
                }
                if (Parameter is not null && Parameter.Value != strVal)
                {
                    Parameter.Value = strVal;
                }
                ShimTrace.Record($"ParameterInstanceRef.Value = '{strVal}'");
                ValueChangedCallback?.Invoke(RefId, strVal);
            }
        }

        public bool IsActive { get; set; } = true;

        public Parameter? Parameter { get; set; }
        public Knx.Ets.Sdk.Product.ParameterRef? ParameterRef { get; set; }
    }

    public class DomObjectCollection<T> : List<T>, IEnumerable<T>, System.Collections.IEnumerable, INotifyCollectionChanged
    {
        public event NotifyCollectionChangedEventHandler? CollectionChanged;

        public new void Add(T item)
        {
            base.Add(item);
            CollectionChanged?.Invoke(this, new NotifyCollectionChangedEventArgs(NotifyCollectionChangedAction.Add, item, Count - 1));
        }

        public new bool Remove(T item)
        {
            var idx = IndexOf(item);
            if (idx < 0) return false;
            RemoveAt(idx);
            CollectionChanged?.Invoke(this, new NotifyCollectionChangedEventArgs(NotifyCollectionChangedAction.Remove, item, idx));
            return true;
        }

        public new void Clear()
        {
            base.Clear();
            CollectionChanged?.Invoke(this, new NotifyCollectionChangedEventArgs(NotifyCollectionChangedAction.Reset));
        }

        public new IEnumerator<T> GetEnumerator()
            => ((IEnumerable<T>)ToArray()).GetEnumerator();

        IEnumerator<T> IEnumerable<T>.GetEnumerator() => GetEnumerator();

        System.Collections.IEnumerator System.Collections.IEnumerable.GetEnumerator() => GetEnumerator();
    }

    public class ParameterInstanceRefCollection : DomObjectCollection<ParameterInstanceRef>
    {
        public ParameterInstanceRef? this[ushort id]
        {
            get
            {
                ShimTrace.Record($"ParameterInstanceRefCollection[{id}] (count={Count})");
                if (id < Count)
                {
                    return ((IList<ParameterInstanceRef>)this)[id];
                }
                var s = id.ToString();
                return this.FirstOrDefault(p =>
                    string.Equals(p.Id, s, StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(p.RefId, s, StringComparison.OrdinalIgnoreCase));
            }
        }

        public ParameterInstanceRef? this[string refId]
        {
            get
            {
                ShimTrace.Record($"ParameterInstanceRefCollection['{refId}'] (count={Count})");
                return this.FirstOrDefault(p =>
                    string.Equals(p.RefId, refId, StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(p.Id, refId, StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(p.Name, refId, StringComparison.OrdinalIgnoreCase));
            }
        }
    }

    public class RefParameterInstanceRefCollection : ParameterInstanceRefCollection
    {
        public ParameterInstanceRefCollection? ParameterInstanceRefs { get; set; }
    }

    public class ModuleInstance : DomObject
    {
        private readonly ParameterInstanceRefCollection _parameterInstanceRefs = [];
        private readonly RefParameterInstanceRefCollection _activeParameterInstanceRefs = [];

        public string ModuleDefId { get; set; } = string.Empty;
        public Knx.Ets.Sdk.Product.ModuleDef? ModuleDef { get; set; }

        public ParameterInstanceRefCollection ParameterInstanceRefs
        {
            get { ShimTrace.Record($"ModuleInstance.ParameterInstanceRefs (count={_parameterInstanceRefs.Count})"); return _parameterInstanceRefs; }
        }

        public RefParameterInstanceRefCollection ActiveParameterInstanceRefs
        {
            get { ShimTrace.Record($"ModuleInstance.ActiveParameterInstanceRefs (count={_activeParameterInstanceRefs.Count})"); return _activeParameterInstanceRefs; }
        }
    }

    public class ModuleInstanceCollection : DomObjectCollection<ModuleInstance>;

    public class ComObject : DomObject
    {
        public uint Number { get; set; }
        public string Text { get; set; } = string.Empty;
        public List<GroupAddress> GroupAddresses { get; } = [];
    }

    public class GroupAddress : DomObject
    {
        public Knx.Ets.Common.Types.GroupAddress Address { get; set; }
        public string DatapointType { get; set; } = string.Empty;
        public string Description { get; set; } = string.Empty;
        public ComObjectInstanceRefCollection ComObjectInstanceRefs { get; } = [];
    }

    public class GroupAddressCollection : DomObjectCollection<GroupAddress>
    {
        public GroupAddress? this[string addressOrId]
        {
            get
            {
                ShimTrace.Record($"GroupAddressCollection['{addressOrId}'] (count={Count})");
                if (Knx.Ets.Common.Types.GroupAddress.TryParse(addressOrId, out var parsed))
                {
                    var byAddr = this.FirstOrDefault(g => g.Address == parsed);
                    if (byAddr is not null) return byAddr;
                }
                return this.FirstOrDefault(g =>
                    string.Equals(g.Id, addressOrId, StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(g.Name, addressOrId, StringComparison.OrdinalIgnoreCase));
            }
        }

        public GroupAddress? this[ushort rawAddress]
            => this.FirstOrDefault(g => g.Address.RawAddress == rawAddress);
    }

    public class ComObjectInstanceRef : DomObject
    {
        public string RefId { get; set; } = string.Empty;
        public uint Number { get; set; }
        public string Text { get; set; } = string.Empty;
        public string FunctionText { get; set; } = string.Empty;
        public string ObjectSize { get; set; } = string.Empty;
        public string DatapointType { get; set; } = string.Empty;
        public bool IsActive { get; set; } = true;
        public Knx.Ets.Sdk.Product.ComObjectRef? ComObjectRef { get; set; }
        public GroupAddressCollection Links { get; } = [];
        public Action<string, string>? LinkAddedCallback { get; set; }
        public Action<string, string>? LinkRemovedCallback { get; set; }

        public void Link(GroupAddress ga)
        {
            if (ga is null) return;
            var added = false;
            if (!Links.Contains(ga))
            {
                Links.Add(ga);
                added = true;
            }
            if (!ga.ComObjectInstanceRefs.Contains(this))
            {
                ga.ComObjectInstanceRefs.Add(this);
            }
            if (added)
            {
                LinkAddedCallback?.Invoke(RefId, ga.Id);
            }
        }

        public bool Unlink(GroupAddress ga)
        {
            if (ga is null) return false;
            var removed = Links.Remove(ga);
            ga.ComObjectInstanceRefs.Remove(this);
            if (removed)
            {
                LinkRemovedCallback?.Invoke(RefId, ga.Id);
            }
            return removed;
        }
    }

    public class ComObjectInstanceRefCollection : DomObjectCollection<ComObjectInstanceRef>
    {
        public ComObjectInstanceRef? this[string idOrRefId]
        {
            get
            {
                ShimTrace.Record($"ComObjectInstanceRefCollection['{idOrRefId}'] (count={Count})");
                return this.FirstOrDefault(c =>
                    string.Equals(c.RefId, idOrRefId, StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(c.Id, idOrRefId, StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(c.Name, idOrRefId, StringComparison.OrdinalIgnoreCase));
            }
        }

        public ComObjectInstanceRef? this[uint number]
            => this.FirstOrDefault(c => c.Number == number);
    }

    public class Line : DomObject
    {
        private readonly List<Device> _devices = [];

        public List<Device> Devices
        {
            get { ShimTrace.Record($"Line.Devices (count={_devices.Count})"); return _devices; }
        }
    }

    public class Area : DomObject
    {
        private readonly List<Line> _lines = [];

        public List<Line> Lines
        {
            get { ShimTrace.Record($"Area.Lines (count={_lines.Count})"); return _lines; }
        }
    }

    public class AddinData : ProjectRelatedObject
    {
        public string Value { get; set; } = string.Empty;
        public byte[] Data { get; set; } = [];
        public System.Xml.XmlDocument? Xml { get; set; }
    }

    public class AddinDataCollection : DomObjectCollection<AddinData>
    {
        public AddinData Add(string name)
        {
            ShimTrace.Record($"AddinDataCollection.Add('{name}')");
            var existing = this[name];
            if (existing is not null)
            {
                return existing;
            }
            var item = new AddinData { Id = name, Name = name };
            base.Add(item);
            return item;
        }

        public AddinData Add(string name, byte[] data)
        {
            ShimTrace.Record($"AddinDataCollection.Add('{name}', bytes={data?.Length ?? 0})");
            var item = Add(name);
            item.Data = data ?? [];
            return item;
        }

        public AddinData Add(string name, string value)
        {
            ShimTrace.Record($"AddinDataCollection.Add('{name}', string)");
            var item = Add(name);
            item.Value = value ?? string.Empty;
            return item;
        }

        public AddinData Add(string name, System.Xml.XmlDocument xml)
        {
            ShimTrace.Record($"AddinDataCollection.Add('{name}', xml)");
            var item = Add(name);
            item.Xml = xml;
            return item;
        }

        public bool Remove(string name)
        {
            var existing = this[name];
            return existing is not null && base.Remove(existing);
        }

        public void Delete(AddinData? item)
        {
            ShimTrace.Record($"AddinDataCollection.Delete('{item?.Name ?? item?.Id}')");
            if (item is not null) base.Remove(item);
        }

        public void Delete(string name)
        {
            var existing = this[name];
            if (existing is not null) Delete(existing);
        }

        public AddinData? this[string name]
        {
            get
            {
                ShimTrace.Record($"AddinDataCollection['{name}'] (count={Count})");
                return this.FirstOrDefault(a =>
                    string.Equals(a.Name, name, StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(a.Id, name, StringComparison.OrdinalIgnoreCase));
            }
        }
    }

    public class Project : DomObject
    {
        private readonly ProjectInfo _projectInformation = new();
        private readonly List<Area> _areas = [];
        private readonly List<Device> _devices = [];
        private readonly List<GroupAddress> _groupAddresses = [];
        private readonly AddinDataCollection _addinData = [];

        public ProjectInfo ProjectInformation
        {
            get { ShimTrace.Record("Project.ProjectInformation"); return _projectInformation; }
        }

        public List<Area> Areas
        {
            get { ShimTrace.Record($"Project.Areas (count={_areas.Count})"); return _areas; }
        }

        public List<Device> Devices
        {
            get { ShimTrace.Record($"Project.Devices (count={_devices.Count})"); return _devices; }
        }

        public List<GroupAddress> GroupAddresses
        {
            get { ShimTrace.Record($"Project.GroupAddresses (count={_groupAddresses.Count})"); return _groupAddresses; }
        }

        public AddinDataCollection AddinData
        {
            get { ShimTrace.Record($"Project.AddinData (count={_addinData.Count})"); return _addinData; }
        }
    }
}

namespace Knx.Ets.Sdk.Product
{
    public class Manufacturer : DomObject
    {
        private int _refId;

        public int RefId
        {
            get { ShimTrace.Record($"Product.Manufacturer.RefId => {_refId}"); return _refId; }
            set => _refId = value;
        }
    }

    public class ApplicationProgram : DomObject
    {
        private string _applicationProgramId = string.Empty;
        private int _applicationNumber;
        private int _applicationVersion;
        private int _manufacturerId;
        private Manufacturer? _manufacturer;

        public string ApplicationProgramId
        {
            get { ShimTrace.Record($"Product.ApplicationProgram.ApplicationProgramId => '{_applicationProgramId}'"); return _applicationProgramId; }
            set => _applicationProgramId = value;
        }

        public int ApplicationNumber
        {
            get { ShimTrace.Record($"Product.ApplicationProgram.ApplicationNumber => {_applicationNumber}"); return _applicationNumber; }
            set => _applicationNumber = value;
        }

        public int ApplicationVersion
        {
            get { ShimTrace.Record($"Product.ApplicationProgram.ApplicationVersion => {_applicationVersion}"); return _applicationVersion; }
            set => _applicationVersion = value;
        }

        public int ManufacturerId
        {
            get { ShimTrace.Record($"Product.ApplicationProgram.ManufacturerId => {_manufacturerId}"); return _manufacturerId; }
            set => _manufacturerId = value;
        }

        public Manufacturer? Manufacturer
        {
            get { ShimTrace.Record($"Product.ApplicationProgram.Manufacturer => {_manufacturer?.Name ?? "null"}"); return _manufacturer; }
            set => _manufacturer = value;
        }
    }

    public class Hardware2Program : DomObject
    {
        private string _mediumType = "TP";
        private ApplicationProgram? _applicationProgram;

        public string MediumType
        {
            get { ShimTrace.Record($"Product.Hardware2Program.MediumType => '{_mediumType}'"); return _mediumType; }
            set => _mediumType = value;
        }

        public ApplicationProgram? ApplicationProgram
        {
            get { ShimTrace.Record($"Product.Hardware2Program.ApplicationProgram => {_applicationProgram?.Id ?? "null"}"); return _applicationProgram; }
            set => _applicationProgram = value;
        }
    }

    public class Product : DomObject
    {
        private string _orderNumber = string.Empty;
        private string _text = string.Empty;
        private string _visibleDescription = string.Empty;
        private Manufacturer? _manufacturer;
        private Hardware2Program? _hardware2Program;
        private ApplicationProgram? _applicationProgram;

        public string OrderNumber
        {
            get { ShimTrace.Record($"Product.OrderNumber => '{_orderNumber}'"); return _orderNumber; }
            set => _orderNumber = value;
        }

        public string Text
        {
            get { ShimTrace.Record($"Product.Text => '{_text}'"); return _text; }
            set => _text = value;
        }

        public string VisibleDescription
        {
            get { ShimTrace.Record($"Product.VisibleDescription => '{_visibleDescription}'"); return _visibleDescription; }
            set => _visibleDescription = value;
        }

        public Manufacturer? Manufacturer
        {
            get { ShimTrace.Record($"Product.Manufacturer => {_manufacturer?.Name ?? "null"}"); return _manufacturer; }
            set => _manufacturer = value;
        }

        public Hardware2Program? Hardware2Program
        {
            get { ShimTrace.Record($"Product.Hardware2Program => {_hardware2Program?.Id ?? "null"}"); return _hardware2Program; }
            set => _hardware2Program = value;
        }

        public ApplicationProgram? ApplicationProgram
        {
            get { ShimTrace.Record($"Product.ApplicationProgram => {_applicationProgram?.Id ?? "null"}"); return _applicationProgram; }
            set => _applicationProgram = value;
        }
    }

    public class Memory : DomObject
    {
        public int Address { get; set; }
        public int Size { get; set; }
        public byte[] Data { get; set; } = [];
    }

    public class Enumeration : DomObject
    {
        public string Text { get; set; } = string.Empty;
        public string Value { get; set; } = string.Empty;
        public int DisplayOrder { get; set; }
    }

    public class ParameterType : DomObject
    {
        public int SizeInBit { get; set; } = 8;
        public string Type { get; set; } = string.Empty;
        public long? MinInclusive { get; set; }
        public long? MaxInclusive { get; set; }
        public List<Enumeration> Enumerations { get; } = [];
    }

    public class Parameter : DomObject
    {
        public string Text { get; set; } = string.Empty;
        public string SuffixText { get; set; } = string.Empty;
        public string Value { get; set; } = string.Empty;
        public string DefaultValue { get; set; } = string.Empty;
        public string Access { get; set; } = "ReadWrite";
        public uint Offset { get; set; }
        public byte BitOffset { get; set; }
        public int SizeInBit { get; set; } = 8;
        public ParameterType? ParameterType { get; set; }
        public Memory? Memory { get; set; }
        public ApplicationProgram? ApplicationProgram { get; set; }
    }

    public class MemoryParameter : Parameter
    {
        public uint MemoryOffset { get; set; }
    }

    public class UnionParameter : MemoryParameter
    {
        public uint UnionOffset { get; set; }
        public byte UnionBitOffset { get; set; }
        public uint UnionSizeInBit { get; set; }
        public bool DefaultUnionParameter { get; set; }
    }

    public class UnionMemoryParameter : UnionParameter;

    public class PropertyParameter : Parameter
    {
        public int ObjectType { get; set; }
        public byte ObjectIndex { get; set; }
        public byte PropertyId { get; set; }
    }

    public class UnionPropertyParameter : PropertyParameter;

    public class ParameterRef : DomObject
    {
        public string Text { get; set; } = string.Empty;
        public string SuffixText { get; set; } = string.Empty;
        public string Value { get; set; } = string.Empty;
        public string DefaultValue { get; set; } = string.Empty;
        public string RefId { get; set; } = string.Empty;
        public string Access { get; set; } = "ReadWrite";
        public Parameter? Parameter { get; set; }
    }

    public class ComObject : DomObject
    {
        public uint Number { get; set; }
        public string Text { get; set; } = string.Empty;
        public string FunctionText { get; set; } = string.Empty;
        public string ObjectSize { get; set; } = string.Empty;
        public int BitLength { get; set; } = 1;
        public string DatapointType { get; set; } = string.Empty;
    }

    public class ComObjectRef : DomObject
    {
        public uint Number { get; set; }
        public string Text { get; set; } = string.Empty;
        public string FunctionText { get; set; } = string.Empty;
        public string ObjectSize { get; set; } = string.Empty;
        public string DatapointType { get; set; } = string.Empty;
        public string RefId { get; set; } = string.Empty;
        public ComObject? ComObject { get; set; }
    }

    public class ModuleDef : DomObject
    {
        public string Text { get; set; } = string.Empty;
    }
}

namespace Knx.Ets.Sdk.Network
{
    [Flags]
    public enum WriteOptions
    {
        None = 0,
        Verify = 1,
    }

    public class DeviceManagement : IDisposable
    {
        public static FalconBusShim? ActiveBus { get; set; }

        public DeviceManagement()
        {
            ShimTrace.Record("DeviceManagement..ctor()");
        }

        public DeviceManagement(Knx.Ets.Common.Types.IndividualAddress individualAddress)
        {
            IndividualAddress = individualAddress;
            ShimTrace.Record($"DeviceManagement..ctor({individualAddress})");
        }

        public DeviceManagement(Project.Device device)
        {
            IndividualAddress = device.TypedIndividualAddress;
            ShimTrace.Record($"DeviceManagement..ctor(Device:{device.TypedIndividualAddress})");
        }

        public Knx.Ets.Common.Types.IndividualAddress IndividualAddress { get; set; }
        public bool IsConnected { get; private set; }
        public int MaxApduLength { get; set; } = 55;
        public int MaxUsedApduLength { get; set; } = 55;

        public void Connect()
        {
            ShimTrace.Record("DeviceManagement.Connect()");
            IsConnected = true;
        }

        public void Connect(bool connectionless)
        {
            _ = connectionless;
            Connect();
        }

        public void Disconnect()
        {
            ShimTrace.Record("DeviceManagement.Disconnect()");
            IsConnected = false;
        }

        public byte[] ReadProperty(byte objectIndex, byte propertyId, ushort startIndex = 1, byte count = 1)
        {
            ShimTrace.Record($"DeviceManagement.ReadProperty(obj={objectIndex}, pid={propertyId}, start={startIndex}, count={count})");
            if (ActiveBus is null) return [];
            var resp = ActiveBus.ReadPropertyAsync(objectIndex, propertyId, startIndex, count).GetAwaiter().GetResult();
            return Convert.FromHexString(resp.DataHex);
        }

        public byte[] ReadProperty(
            byte objectIndex,
            byte propertyId,
            Knx.Ets.Common.Types.Enumerations.PropType propType,
            ushort startIndex,
            ushort count,
            uint timeout)
        {
            _ = timeout;
            ShimTrace.Record($"DeviceManagement.ReadProperty(obj={objectIndex}, pid={propertyId}, type={propType}, start={startIndex}, count={count})");
            if (ActiveBus is null) return [];
            var elemSize = Knx.Ets.Common.Types.PropTypeExtension.Size(propType);
            var resp = ActiveBus.ReadPropertyAsync(
                    objectIndex,
                    propertyId,
                    startIndex,
                    Math.Max((ushort)1, count),
                    elementSizeBytes: elemSize)
                .GetAwaiter().GetResult();
            return Convert.FromHexString(resp.DataHex);
        }

        public byte[] WriteProperty(byte objectIndex, byte propertyId, byte[] data, ushort startIndex = 1, byte count = 1)
        {
            ShimTrace.Record($"DeviceManagement.WriteProperty(obj={objectIndex}, pid={propertyId}, len={data.Length})");
            if (ActiveBus is null) return [];
            var resp = ActiveBus.WritePropertyAsync(objectIndex, propertyId, data, startIndex, count).GetAwaiter().GetResult();
            return Convert.FromHexString(resp.DataHex);
        }

        public void WriteProperty(
            byte objectIndex,
            byte propertyId,
            Knx.Ets.Common.Types.Enumerations.PropType propType,
            ushort startIndex,
            ushort count,
            byte[] data,
            uint timeout)
        {
            _ = propType;
            _ = timeout;
            ShimTrace.Record($"DeviceManagement.WriteProperty(obj={objectIndex}, pid={propertyId}, type={propType}, start={startIndex}, count={count}, len={data.Length})");
            if (ActiveBus is null) return;
            _ = ActiveBus.WritePropertyAsync(objectIndex, propertyId, data, startIndex, Math.Max((ushort)1, count))
                .GetAwaiter().GetResult();
        }

        public void WriteProperty(
            byte objectIndex,
            byte propertyId,
            Knx.Ets.Common.Types.Enumerations.PropType propType,
            ushort startIndex,
            ushort count,
            byte[] data,
            byte[]? mask,
            WriteOptions options)
        {
            _ = propType;
            _ = mask;
            _ = options;
            ShimTrace.Record($"DeviceManagement.WriteProperty(obj={objectIndex}, pid={propertyId}, type={propType}, start={startIndex}, count={count}, len={data.Length}, opts={options})");
            if (ActiveBus is null) return;
            _ = ActiveBus.WritePropertyAsync(objectIndex, propertyId, data, startIndex, Math.Max((ushort)1, count))
                .GetAwaiter().GetResult();
        }

        public byte[] ReadMemory(ushort address, int length)
        {
            ShimTrace.Record($"DeviceManagement.ReadMemory(addr=0x{address:X4}, len={length})");
            if (ActiveBus is null) return [];
            var resp = ActiveBus.ReadMemoryAsync(address, length).GetAwaiter().GetResult();
            return Convert.FromHexString(resp.DataHex);
        }

        public bool WriteMemory(ushort address, byte[] data)
        {
            ShimTrace.Record($"DeviceManagement.WriteMemory(addr=0x{address:X4}, len={data.Length})");
            if (ActiveBus is null) return false;
            var resp = ActiveBus.WriteMemoryVerifiedAsync(address, data).GetAwaiter().GetResult();
            return resp.Verified;
        }

        public void Restart()
        {
            ShimTrace.Record("DeviceManagement.Restart()");
            if (ActiveBus is null) return;
            _ = ActiveBus.RestartAsync().GetAwaiter().GetResult();
            IsConnected = false;
        }

        public byte InvokeFunctionProperty(byte objectIndex, byte propertyId, byte[] data, out byte[] result)
        {
            ShimTrace.Record($"DeviceManagement.InvokeFunctionProperty(obj={objectIndex}, pid={propertyId}, len={data?.Length ?? 0})");
            if (ActiveBus is null)
            {
                result = [];
                return 0;
            }
            var resp = ActiveBus.InvokeFunctionPropertyAsync(objectIndex, propertyId, data ?? [])
                .GetAwaiter().GetResult();
            result = string.IsNullOrEmpty(resp.DataHex) ? [] : Convert.FromHexString(resp.DataHex);
            return resp.ReturnCode;
        }

        public void Dispose()
        {
            ShimTrace.Record("DeviceManagement.Dispose()");
        }
    }

    public class LocalGatewayConfiguration
    {
        public string Name { get; set; } = "wkx-knx";
        public string IpAddress { get; set; } = "127.0.0.1";
        public int Port { get; set; } = 3671;
        public bool UseNat { get; set; }
        public Knx.Ets.Common.Types.IndividualAddress IndividualAddress { get; set; } = Knx.Ets.Common.Types.IndividualAddress.Parse("1.1.0");
        public string MediumType { get; set; } = "TP";
        public int ApduLength { get; set; } = 55;
        public int MaxApduLength { get; set; } = 55;
        public string SerialNumber { get; set; } = string.Empty;
        public string MacAddress { get; set; } = string.Empty;
    }

    public class NetworkManagement : DeviceManagement
    {
        public LocalGatewayConfiguration LocalGatewayConfiguration { get; set; } = new();

        public NetworkManagement() { }
        public NetworkManagement(Knx.Ets.Common.Types.IndividualAddress individualAddress) : base(individualAddress) { }
        public NetworkManagement(Project.Device device) : base(device) { }
        public NetworkManagement(Project.Line line)
        {
            if (line?.Devices.FirstOrDefault() is { } dev)
            {
                IndividualAddress = dev.TypedIndividualAddress;
            }
            ShimTrace.Record($"NetworkManagement..ctor(Line:{line?.Name})");
        }
        public NetworkManagement(Project.Project project) { _ = project; }
    }
}
