namespace System.AddIn
{
    [AttributeUsage(AttributeTargets.Class)]
    public sealed class AddInAttribute : Attribute
    {
        public AddInAttribute(string name) => Name = name;
        public string Name { get; }
        public string? Description { get; set; }
        public string? Publisher { get; set; }
        public string? Version { get; set; }
    }
}

namespace System.AddIn.Pipeline
{
    [AttributeUsage(AttributeTargets.Class | AttributeTargets.Interface)]
    public sealed class AddInBaseAttribute : Attribute
    {
        public Type[]? ActivatableAs { get; set; }
    }

    [AttributeUsage(AttributeTargets.Class)]
    public sealed class AddInContractAttribute : Attribute;

    [AttributeUsage(AttributeTargets.Class)]
    public sealed class QualificationDataAttribute : Attribute
    {
        public QualificationDataAttribute(string name, string value)
        {
            Name = name;
            Value = value;
        }
        public string Name { get; }
        public string Value { get; }
    }
}
