using Godot;

[GlobalClass]
public partial class Tank : Node2D
{
    [Export] public int Armor { get; set; } = 3;
    [Signal] public delegate void HitEventHandler(int damage);

    public int Shoot(int power)
    {
        EmitSignal(SignalName.Hit, power);
        return power * 2;
    }

    // C# has no Ember types: it reaches an Ember node by name, as it does with GDScript today.
    public void Use(Node ember)
    {
        ember.Set("fuel", 40);
        GD.Print("C# reads fuel: ", ember.Get("fuel"), ", calls drive(5): ", ember.Call("drive", 5));
        ember.Connect("empty", Callable.From((int trips) => GD.Print("C# hears the signal, trips: ", trips)));
        ember.Call("drive", 100);
    }
}
