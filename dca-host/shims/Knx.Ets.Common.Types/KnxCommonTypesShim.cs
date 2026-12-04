namespace Knx.Ets.Common.Types
{
    public enum GroupAddressStyle
    {
        ThreeLevel = 0,
        TwoLevel = 1,
        Free = 2,
    }

    public readonly record struct IndividualAddress(byte Area, byte Line, byte Device) : IComparable<IndividualAddress>
    {
        public ushort RawAddress => (ushort)((Area << 12) | (Line << 8) | Device);

        public static IndividualAddress Parse(string value)
        {
            if (TryParse(value, out var result))
            {
                return result;
            }
            throw new FormatException($"Invalid KNX IndividualAddress '{value}'");
        }

        public static bool TryParse(string? value, out IndividualAddress result)
        {
            result = default;
            if (string.IsNullOrWhiteSpace(value)) return false;

            var parts = value.Trim().Split('.');
            if (parts.Length == 3 &&
                byte.TryParse(parts[0], out var area) && area <= 15 &&
                byte.TryParse(parts[1], out var line) && line <= 15 &&
                byte.TryParse(parts[2], out var dev))
            {
                result = new IndividualAddress(area, line, dev);
                return true;
            }
            return false;
        }

        public static IndividualAddress FromUInt16(ushort raw)
            => new((byte)((raw >> 12) & 0x0F), (byte)((raw >> 8) & 0x0F), (byte)(raw & 0xFF));

        public int CompareTo(IndividualAddress other) => RawAddress.CompareTo(other.RawAddress);
        public static bool operator <(IndividualAddress left, IndividualAddress right) => left.RawAddress < right.RawAddress;
        public static bool operator <=(IndividualAddress left, IndividualAddress right) => left.RawAddress <= right.RawAddress;
        public static bool operator >(IndividualAddress left, IndividualAddress right) => left.RawAddress > right.RawAddress;
        public static bool operator >=(IndividualAddress left, IndividualAddress right) => left.RawAddress >= right.RawAddress;

        public override string ToString() => $"{Area}.{Line}.{Device}";
    }

    public readonly record struct GroupAddress(ushort RawAddress) : IComparable<GroupAddress>
    {
        public byte Main => (byte)((RawAddress >> 11) & 0x1F);
        public byte Middle => (byte)((RawAddress >> 8) & 0x07);
        public byte Sub => (byte)(RawAddress & 0xFF);
        public ushort TwoLevelSub => (ushort)(RawAddress & 0x07FF);

        public static GroupAddress Parse(string value)
        {
            if (TryParse(value, out var result))
            {
                return result;
            }
            throw new FormatException($"Invalid KNX GroupAddress '{value}'");
        }

        public static bool TryParse(string? value, out GroupAddress result)
        {
            result = default;
            if (string.IsNullOrWhiteSpace(value)) return false;

            var trimmed = value.Trim();
            var parts = trimmed.Split('/');
            if (parts.Length == 3 &&
                byte.TryParse(parts[0], out var main) && main <= 31 &&
                byte.TryParse(parts[1], out var mid) && mid <= 7 &&
                byte.TryParse(parts[2], out var sub))
            {
                result = new GroupAddress((ushort)((main << 11) | (mid << 8) | sub));
                return true;
            }

            if (parts.Length == 2 &&
                byte.TryParse(parts[0], out var main2) && main2 <= 31 &&
                ushort.TryParse(parts[1], out var sub2) && sub2 <= 2047)
            {
                result = new GroupAddress((ushort)((main2 << 11) | sub2));
                return true;
            }

            if (parts.Length == 1 && ushort.TryParse(trimmed, out var raw))
            {
                result = new GroupAddress(raw);
                return true;
            }

            return false;
        }

        public static GroupAddress FromUInt16(ushort raw) => new(raw);

        public int CompareTo(GroupAddress other) => RawAddress.CompareTo(other.RawAddress);
        public static bool operator <(GroupAddress left, GroupAddress right) => left.RawAddress < right.RawAddress;
        public static bool operator <=(GroupAddress left, GroupAddress right) => left.RawAddress <= right.RawAddress;
        public static bool operator >(GroupAddress left, GroupAddress right) => left.RawAddress > right.RawAddress;
        public static bool operator >=(GroupAddress left, GroupAddress right) => left.RawAddress >= right.RawAddress;

        public string ToString(GroupAddressStyle style) => style switch
        {
            GroupAddressStyle.TwoLevel => $"{Main}/{TwoLevelSub}",
            GroupAddressStyle.Free => RawAddress.ToString(),
            _ => $"{Main}/{Middle}/{Sub}",
        };

        public override string ToString() => $"{Main}/{Middle}/{Sub}";
    }

    public readonly record struct MaskVersion(ushort Value)
    {
        public override string ToString() => $"{Value:X4}";
    }

    public sealed record DatapointType(int MainNumber, int? SubNumber, string Id, string Name);
    public sealed record ApplicationProgramId(string Id);
    public sealed record HardwareId(string Id);

    public static class PropTypeExtension
    {
        public static byte GetByteCountForReadAccess(this Enumerations.PropType propType)
            => (byte)Size(propType);

        public static byte GetByteCountForWriteAccess(this Enumerations.PropType propType)
            => (byte)Size(propType);

        public static int Size(this Enumerations.PropType propType) => propType switch
        {
            Enumerations.PropType.Control or Enumerations.PropType.Char or Enumerations.PropType.UnsignedChar
                or Enumerations.PropType.BinaryInformation or Enumerations.PropType.Bitset8
                or Enumerations.PropType.Enum8 or Enumerations.PropType.Scaling or Enumerations.PropType.Generic01 => 1,
            Enumerations.PropType.Int or Enumerations.PropType.UnsignedInt or Enumerations.PropType.KnxFloat
                or Enumerations.PropType.Bitset16 or Enumerations.PropType.Version
                or Enumerations.PropType.Generic02 => 2,
            Enumerations.PropType.Date or Enumerations.PropType.Time or Enumerations.PropType.Generic03 => 3,
            Enumerations.PropType.Long or Enumerations.PropType.UnsignedLong or Enumerations.PropType.Float
                or Enumerations.PropType.Generic04 => 4,
            Enumerations.PropType.Double or Enumerations.PropType.DateTime or Enumerations.PropType.Generic08 => 8,
            >= Enumerations.PropType.Generic01 and <= Enumerations.PropType.Generic20
                => (byte)propType - (byte)Enumerations.PropType.Generic01 + 1,
            _ => 1,
        };
    }
}

namespace Knx.Ets.Common.Types.Enumerations
{
    public enum PropType : byte
    {
        Control = 0,
        Char = 1,
        UnsignedChar = 2,
        Int = 3,
        UnsignedInt = 4,
        KnxFloat = 5,
        Date = 6,
        Time = 7,
        Long = 8,
        UnsignedLong = 9,
        Float = 10,
        Double = 11,
        CharBlock = 12,
        PollGroupSettings = 13,
        ShortCharBlock = 14,
        DateTime = 15,
        VariableLength = 16,
        Generic01 = 17,
        Generic02 = 18,
        Generic03 = 19,
        Generic04 = 20,
        Generic05 = 21,
        Generic06 = 22,
        Generic07 = 23,
        Generic08 = 24,
        Generic09 = 25,
        Generic10 = 26,
        Generic11 = 27,
        Generic12 = 28,
        Generic13 = 29,
        Generic14 = 30,
        Generic15 = 31,
        Generic16 = 32,
        Generic17 = 33,
        Generic18 = 34,
        Generic19 = 35,
        Generic20 = 36,
        Utf8 = 47,
        Version = 48,
        AlarmInfo = 49,
        BinaryInformation = 50,
        Bitset8 = 51,
        Bitset16 = 52,
        Enum8 = 53,
        Scaling = 54,
        Function = 62,
        Escape = 63,
    }
}
