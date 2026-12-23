# What `rig.inspect` says of each kind of place

Each time the way rigs are found was changed, a neighbouring case broke. So every case is written here, and `tests/cases.rs` reads this file and checks each one. **Add the case first, then change the code.**

Each case has a place and what inspecting parts of it says. `.` is the whole place, the first line. Everything the answer to `.` lists must have a line too. The test also checks, for these and for thousands of random places, that every joint is either in something listed or among `other_joints`, and that everything listed can be inspected, if no other has its path.

In a place, a line is a name and what it is: a class, `part` (unanchored) or `anchored`. `R6` is a character with a `Humanoid`, `R6 Actor` one whose model is an `Actor`, and `without Neck` leaves that joint out, with a weld instead. `car` is a model with a `Chassis` and a `Wheel` model that has a joint of its own (`Tyre` to `Cap`) and hangs on a hinge. `A > B` is a `Motor6D` that moves B, `A off B` one that is off, `A = B` a weld, `A x B` a weld that is off, `A ~ B` a hinge. A line that the test can't read fails it.

## Folders and maps

### One door in a folder

    Door Folder
      Frame anchored
      Leaf part
      Frame > Leaf

- `.`: a rig

### Two doors in folders of their own

    All Folder
      Door1 Folder
        Frame anchored
        Leaf part
        Frame > Leaf
      Door2 Folder
        Frame anchored
        Leaf part
        Frame > Leaf

- `.`: holds Door1, Door2
- `Door1`, `Door2`: a rig

### Doors in folders on one wall, in a model

    House Model
      Wall anchored
      Door1 Folder
        Leaf part
      Door2 Folder
        Leaf part
      Wall > Door1.Leaf
      Wall > Door2.Leaf

- `.`: maybe several rigs; same_name Door1.Leaf, Door2.Leaf

### The same with actors

    House Model
      Wall anchored
      Door1 Actor
        Leaf part
      Door2 Actor
        Leaf part
      Wall > Door1.Leaf
      Wall > Door2.Leaf

- `.`: maybe several rigs; same_name Door1.Leaf, Door2.Leaf

### A folder in a folder, each with a joint

    All Folder
      Crane Folder
        Base anchored
        Arm part
        Base > Arm
        Lamp Folder
          Post anchored
          Head part
          Post > Head

- `.`: holds Crane; some hold others
- `Crane`: maybe several rigs

### Doors in folders, and a joint beside them

    All Folder
      Door1 Folder
        Frame anchored
        Leaf part
        Frame > Leaf
      Door2 Folder
        Frame anchored
        Leaf part
        Frame > Leaf
      Post anchored
      Sign part
      Post > Sign

- `.`: holds Door1, Door2; 1 other joint
- `Door1`, `Door2`: a rig

### A crane straight in a folder, with its arms in folders

    Crane Folder
      Base anchored
      Left Folder
        Upper part
        Lower part
        Upper > Lower
      Right Folder
        Upper part
        Lower part
        Upper > Lower
      Base > Left.Upper
      Base > Right.Upper

- `.`: maybe several rigs; same_name Left.Upper, Right.Upper; same_name Left.Lower, Right.Lower

### The same with one arm that came off

    Crane Folder
      Base anchored
      Left Folder
        Upper part
        Lower part
        Upper > Lower
      Right Folder
        Upper part
        Lower part
        Upper > Lower
      Base > Left.Upper

- `.`: maybe several rigs; same_name Left.Lower, Right.Lower; not_connected Right.Upper

### The same with that arm's joint turned off

    Crane Folder
      Base anchored
      Left Folder
        Upper part
        Lower part
        Upper > Lower
      Right Folder
        Upper part
        Lower part
        Upper > Lower
      Base > Left.Upper
      Base off Right.Upper

- `.`: maybe several rigs; disabled; same_name Left.Lower, Right.Lower

### The same with both arms' joints turned off

    Crane Folder
      Base anchored
      Left Folder
        Upper part
        Lower part
        Upper > Lower
      Right Folder
        Upper part
        Lower part
        Upper > Lower
      Base off Left.Upper
      Base off Right.Upper

- `.`: maybe several rigs; disabled; disabled; same_name Left.Lower, Right.Lower

### A crane with one arm of four still on

    Crane Folder
      Base anchored
      A Folder
        Upper part
        Lower part
        Upper > Lower
      B Folder
        Upper part
        Lower part
        Upper > Lower
      C Folder
        Upper part
        Lower part
        Upper > Lower
      D Folder
        Upper part
        Lower part
        Upper > Lower
      Base > A.Upper

- `.`: maybe several rigs; same_name A.Lower, B.Lower, C.Lower, D.Lower; not_connected B.Upper; not_connected C.Upper; not_connected D.Upper

### Lamps in folders, one of them welded to the ground, and a sign's joint

    Street Folder
      Ground anchored
      Lamp1 Folder
        Post part
        Shade part
        Post > Shade
      Lamp2 Folder
        Post part
        Shade part
        Post > Shade
      Lamp3 Folder
        Post part
        Shade part
        Post > Shade
      Lamp4 Folder
        Post part
        Shade part
        Post > Shade
      Lamp5 Folder
        Post part
        Shade part
        Post > Shade
      Ground = Lamp1.Post
      Sign part
      Ground > Sign

- `.`: holds Lamp1, Lamp2, Lamp3, Lamp4, Lamp5; 1 other joint
- `Lamp1`, `Lamp2`, `Lamp3`, `Lamp4`, `Lamp5`: a rig

### The same with two of the five welded, which is less than half

    Street Folder
      Ground anchored
      Lamp1 Folder
        Post part
        Shade part
        Post > Shade
      Lamp2 Folder
        Post part
        Shade part
        Post > Shade
      Lamp3 Folder
        Post part
        Shade part
        Post > Shade
      Lamp4 Folder
        Post part
        Shade part
        Post > Shade
      Lamp5 Folder
        Post part
        Shade part
        Post > Shade
      Ground = Lamp1.Post
      Ground = Lamp2.Post
      Sign part
      Ground > Sign

- `.`: holds Lamp1, Lamp2, Lamp3, Lamp4, Lamp5; 1 other joint
- `Lamp1`, `Lamp2`, `Lamp3`, `Lamp4`, `Lamp5`: a rig

### The same with two of four welded, which is half

    Street Folder
      Ground anchored
      Lamp1 Folder
        Post part
        Shade part
        Post > Shade
      Lamp2 Folder
        Post part
        Shade part
        Post > Shade
      Lamp3 Folder
        Post part
        Shade part
        Post > Shade
      Lamp4 Folder
        Post part
        Shade part
        Post > Shade
      Ground = Lamp1.Post
      Ground = Lamp2.Post
      Sign part
      Ground > Sign

- `.`: maybe several rigs; same_name Lamp1.Shade, Lamp2.Shade, Lamp3.Shade, Lamp4.Shade; not_connected Lamp3.Post; not_connected Lamp4.Post

### Doors in folders that are welded to a wall, and a sign's joint

    House Folder
      Wall anchored
      Door1 Folder
        Frame part
        Leaf part
        Frame > Leaf
      Door2 Folder
        Frame part
        Leaf part
        Frame > Leaf
      Wall = Door1.Frame
      Wall = Door2.Frame
      Sign part
      Wall > Sign

- `.`: maybe several rigs; same_name Door1.Leaf, Door2.Leaf

### Cars in a folder with a controller of its own

    All Folder
      Show Folder
        Mind AnimationController
        Red car
        Blue car

- `.`: holds Show
- `Show`: holds Red, Blue

### Doors in folders, in a folder with a controller of its own

    All Folder
      Show Folder
        Mind AnimationController
        Door1 Folder
          Frame anchored
          Leaf part
          Frame > Leaf
        Door2 Folder
          Frame anchored
          Leaf part
          Frame > Leaf

- `.`: holds Show
- `Show`: holds Door1, Door2

### Cars of one name

    All Folder
      Car car
      Car car
      Bus car

- `.`: holds Car, Car, Bus; some share a path
- `Car`: refused, several have this path
- `Bus`: a rig

### A door straight in a folder with a car

    All Folder
      Frame anchored
      Leaf part
      Frame > Leaf
      Car car

- `.`: holds Car; 1 other joint
- `Car`: a rig

### A door in a folder that also has a car

    All Folder
      Garage Folder
        Frame anchored
        Leaf part
        Frame > Leaf
        Car car

- `.`: holds Garage.Car; 1 other joint
- `Garage.Car`: a rig
- `Garage`: holds Car; 1 other joint

### Loose props beside a door in a folder

    Shed Folder
      Frame anchored
      Leaf part
      Frame > Leaf
      Crate part
      Barrel part

- `.`: a rig

### Nothing with a joint

    All Folder
      Crate Model
        Side part
        Lid part
        Side = Lid

- `.`: no joints

### Joints that hold nothing, or lie beside what they hold

    All Folder
      Machine Model
        Parts Model
          Base anchored
          Arm part
        Joints Folder
          Parts.Base > Parts.Arm

- `.`: holds Machine
- `Machine`: a rig

## Maps with characters

### Two characters and a door in a folder

    All Folder
      Map Model
        Guard R6
        Shop R6
        Door Folder
          Frame anchored
          Leaf part
          Frame > Leaf

- `.`: holds Map.Guard, Map.Shop, Map.Door
- `Map`: holds Guard, Shop, Door
- `Map.Guard`, `Map.Shop`, `Map.Door`: a rig

### Two characters, two cars, and doors in a folder, in a model and straight in the map

    All Folder
      Map Model
        Guard R6
        Shop R6
        Red car
        Blue car
        Door Folder
          Frame anchored
          Leaf part
          Frame > Leaf
        Gate Model
          Frame anchored
          Leaf part
          Frame > Leaf
        Post anchored
        Hatch part
        Post > Hatch

- `.`: holds Map.Guard, Map.Shop, Map.Red, Map.Blue, Map.Door, Map.Gate; 1 other joint
- `Map.Guard`, `Map.Shop`, `Map.Red`, `Map.Blue`, `Map.Door`, `Map.Gate`: a rig

### One character, a car, and a door straight in the map

    All Folder
      Map Model
        Guard R6
        Red car
        Post anchored
        Hatch part
        Post > Hatch

- `.`: holds Map; some hold others
- `Map`: maybe several rigs; not_connected Red.Chassis
- `Map.Guard`, `Map.Red`: a rig

### Cars, and a door straight in the map

    All Folder
      Map Model
        Red car
        Blue car
        Post anchored
        Hatch part
        Post > Hatch

- `.`: holds Map; some hold others
- `Map`: maybe several rigs; same_name Red.Wheel.Cap, Blue.Wheel.Cap; not_connected Red.Chassis; not_connected Blue.Chassis

### Cars and a character that a model only groups

    All Folder
      Map Model
        Guard R6
        Red car
        Blue car

- `.`: holds Map.Guard, Map.Red, Map.Blue
- `Map.Guard`, `Map.Red`, `Map.Blue`: a rig

### Two characters that are actors

    All Folder
      Enemies Model
        One R6 Actor
        Two R6 Actor

- `.`: holds Enemies.One, Enemies.Two
- `Enemies`: holds One, Two
- `Enemies.One`, `Enemies.Two`: a rig

### Two skinned creatures that are one part each

    All Folder
      Zoo Model
        Wolf part
          Spine Bone
          Mind AnimationController
        Bear part
          Spine Bone
          Mind AnimationController

- `.`: holds Zoo.Wolf, Zoo.Bear
- `Zoo`: holds Wolf, Bear
- `Zoo.Wolf`, `Zoo.Bear`: a rig

### Two characters without joints, and a door

    All Folder
      Map Model
        One Model
          Mind Humanoid
        Two Model
          Mind Humanoid
        Frame anchored
        Leaf part
        Frame > Leaf

- `.`: holds Map
- `Map`: a rig

### A character whose body is a model of its own

    All Folder
      Guard Model
        Mind Humanoid
        Body body

- `.`: holds Guard
- `Guard`: a rig

### Two characters held together

    All Folder
      X R6
      Y R6
      X.Torso > Y.Torso

- `.`: holds X, Y; 1 other joint
- `X`, `Y`: a rig

## Vehicles

### Cars, each named once and not its wheels

    All Folder
      Red car
      Fleet Model
        Blue car
        Green car

- `.`: holds Red, Fleet.Blue, Fleet.Green
- `Red`, `Fleet.Blue`, `Fleet.Green`: a rig
- `Fleet`: maybe several rigs; same_name Blue.Wheel.Cap, Green.Wheel.Cap; not_connected Green.Chassis

### A car that is an actor

    All Folder
      Car Actor
        Chassis part
        Wheel Model
          Tyre part
          Cap part
          Tyre > Cap
        Chassis ~ Wheel.Tyre

- `.`: holds Car
- `Car`: a rig

### Tools whose handle is joined to a part of a model in them

    All Folder
      Drill Tool
        Handle part
        Bit Model
          Tip part
        Handle > Bit.Tip
      Saw Tool
        Handle part
        Blade Model
          Disc part
        Handle > Blade.Disc

- `.`: holds Drill, Saw
- `Drill`, `Saw`: a rig

### A truck hitched to its trailer

    All Folder
      Truck car
      Trailer car
      Truck.Chassis ~ Trailer.Chassis

- `.`: holds Truck, Trailer
- `Truck`, `Trailer`: a rig

### Cars in a model, held together only by a weld that is off

    All Folder
      Fleet Model
        Red car
        Blue car
        Red.Chassis x Blue.Chassis

- `.`: holds Fleet.Red, Fleet.Blue
- `Fleet.Red`, `Fleet.Blue`: a rig

### A truck and its trailer, hitched by a joint

    All Folder
      Truck.Chassis > Trailer.Chassis
      Truck car
      Trailer car

- `.`: holds Truck, Trailer; 1 other joint
- `Truck`, `Trailer`: a rig

### Cars welded to the floor of their map

    All Folder
      Map Model
        Floor anchored
        Red car
        Blue car
        Floor = Red.Chassis
        Floor = Blue.Chassis

- `.`: holds Map
- `Map`: maybe several rigs; same_name Red.Wheel.Cap, Blue.Wheel.Cap

### Cars moved by joints of the floor

    Map Model
      Floor anchored
      Red car
      Blue car
      Floor > Red.Chassis
      Floor > Blue.Chassis

- `.`: maybe several rigs; same_name Red.Chassis, Blue.Chassis; same_name Red.Wheel.Cap, Blue.Wheel.Cap

### Cars in a model with a controller of its own

    Show Model
      Mind AnimationController
      Red car
      Blue car

- `.`: maybe several rigs; same_name Red.Wheel.Cap, Blue.Wheel.Cap; not_connected Blue.Chassis

### Machines that differ, with nothing wrong

    Yard Model
      Door Model
        Frame anchored
        Leaf part
        Frame > Leaf
      Fan Model
        Motor anchored
        Blade part
        Motor > Blade

- `.`: maybe several rigs

### The same with a controller over both

    Yard Model
      Mind AnimationController
      Door Model
        Frame anchored
        Leaf part
        Frame > Leaf
      Fan Model
        Motor anchored
        Blade part
        Motor > Blade

- `.`: maybe several rigs

### Two machines whose parts lie side by side

    Yard Model
      Base anchored
      Arm part
      Base > Arm
      Post anchored
      Fan part
      Post > Fan

- `.`: maybe several rigs

### The same with a controller, which makes them one

    Yard Model
      Mind AnimationController
      Base anchored
      Arm part
      Base > Arm
      Post anchored
      Fan part
      Post > Fan

- `.`: a rig

## Machines and their base

### A crane

    Crane Model
      Base anchored
      Yoke part
      Barrel part
      Base > Yoke
      Yoke > Barrel

- `.`: a rig

### A crane that came off its base

    Crane Model
      Base anchored
      Yoke part
      Barrel part
      Yoke > Barrel

- `.`: maybe several rigs; not_connected Yoke

### The same with a controller

    Crane Model
      Mind AnimationController
      Base anchored
      Yoke part
      Barrel part
      Yoke > Barrel

- `.`: maybe several rigs; not_connected Yoke

### A crane held to its base only by a weld that is off

    Crane Model
      Base anchored
      Yoke part
      Barrel part
      Base x Yoke
      Yoke > Barrel

- `.`: maybe several rigs; not_connected Yoke

### A creature beside something anchored in its own model

    Wolf Model
      Mind AnimationController
      RootPart part
      Mesh part
      Trigger anchored
      RootPart > Mesh

- `.`: maybe several rigs; not_connected RootPart

### A crane whose last arm came off

    Crane Model
      Base anchored
      Yoke part
      Barrel part
      Base > Yoke

- `.`: a rig; not_connected Barrel

### A car on a platform it only stands on

    Show Model
      Platform anchored
      Car car

- `.`: maybe several rigs; not_connected Car.Chassis

### A car with nothing anchored

    Car car

- `.`: a rig

### A machine held by a weld or a hinge

    Crane Model
      Base anchored
      Yoke part
      Barrel part
      Base ~ Yoke
      Yoke > Barrel

- `.`: a rig

## Characters and what is around them

### A character beside loose anchored scenery

    Scene Model
      Guard R6
      Rock anchored
      Bush anchored

- `.`: a rig

### The scenery in the character's own model

    Guard R6
      Rock anchored

- `.`: a rig

### A creature that only bones move, beside scenery

    Scene Model
      Wolf part
        Spine Bone
      Rock anchored

- `.`: a rig

### A missing neck

    Guard R6 without Neck

- `.`: a rig; missing_joint Torso, Head

### A pet with a neck doesn't hide a missing one

    Guard R6 without Neck
      Pet Model
        Torso part
        Head part
        Torso > Head
      Torso = Pet.Torso

- `.`: a rig; missing_joint Torso, Head

### Nor does a pet with a whole body

    Guard R6 without Neck
      Pet body
      Torso = Pet.Torso

- `.`: a rig; same_name Torso, Pet.Torso; same_name Left Arm, Pet.Left Arm; same_name Right Arm, Pet.Right Arm; same_name Left Leg, Pet.Left Leg; same_name Right Leg, Pet.Right Leg; missing_joint Torso, Head

### A sound character with a pet

    Guard R6
      Pet Folder
        Torso part
        Head part
        Torso > Head
      Torso = Pet.Torso

- `.`: a rig; same_name Head, Pet.Head

### A hitbox around a body in a model of its own

    Guard Model
      HumanoidRootPart part
      Torso part
      Body R6
      HumanoidRootPart = Body.Torso
      Torso = Body.Torso

- `.`: a rig

### The same with the controller outside

    Guard Model
      Mind Humanoid
      HumanoidRootPart part
      Torso part
      Body body
      HumanoidRootPart = Body.Torso
      Torso = Body.Torso

- `.`: a rig

### The same with a missing neck

    Guard Model
      Mind Humanoid
      HumanoidRootPart part
      Torso part
      Body body without Neck
      HumanoidRootPart = Body.Torso
      Torso = Body.Torso

- `.`: a rig; missing_joint Body.Torso, Body.Head

### A controller in the head

    Guard R6 without Neck
      Head.Mind AnimationController

- `.`: a rig; missing_joint Torso, Head

### A character in a tool's or an accessory's company

    Guard R6
      Hat Accessory
        Handle part
      Sword Tool
        Handle part
        Blade part
        Handle > Blade

- `.`: a rig
