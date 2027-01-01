// Clean-room MIT deterministic wire schema extractor for OpenDreamClient + RobustToolbox.
// Inspects compiled Robust.Shared, Robust.Client, Robust.Client.WebView, OpenDreamShared,
// and OpenDreamClient assemblies using the exact same ReflectionManager, RobustSerializer
// (NetSerializer), and ComponentFactory registration pipeline executed by OpenDreamClient.

using System.Collections;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.Loader;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace SchemaExtractor;

internal sealed class Program
{
    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        WriteIndented = true,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
    };

    public static int Main(string[] args)
    {
        string? binDir = null;
        string? outPath = null;
        string? engineVersion = null;
        string? opendreamCommit = null;
        string? robustCommit = null;
        string forkId = "dmrun-opendream";

        for (var i = 0; i < args.Length; i++)
        {
            switch (args[i])
            {
                case "--bin-dir":
                    binDir = RequireArg(args, ref i, "--bin-dir");
                    break;
                case "--out":
                    outPath = RequireArg(args, ref i, "--out");
                    break;
                case "--engine-version":
                    engineVersion = RequireArg(args, ref i, "--engine-version");
                    break;
                case "--opendream-commit":
                    opendreamCommit = RequireArg(args, ref i, "--opendream-commit");
                    break;
                case "--robust-commit":
                    robustCommit = RequireArg(args, ref i, "--robust-commit");
                    break;
                case "--fork-id":
                    forkId = RequireArg(args, ref i, "--fork-id");
                    break;
                case "-h":
                case "--help":
                    PrintUsage();
                    return 0;
                default:
                    Console.Error.WriteLine($"Unknown argument: {args[i]}");
                    PrintUsage();
                    return 2;
            }
        }

        if (string.IsNullOrWhiteSpace(binDir) || string.IsNullOrWhiteSpace(outPath))
        {
            Console.Error.WriteLine("Error: --bin-dir and --out are required.");
            PrintUsage();
            return 2;
        }

        binDir = Path.GetFullPath(binDir);
        outPath = Path.GetFullPath(outPath);

        if (!Directory.Exists(binDir))
        {
            Console.Error.WriteLine($"Error: --bin-dir does not exist: {binDir}");
            return 1;
        }

        var openDreamClientDll = Path.Combine(binDir, "OpenDreamClient.dll");
        if (!File.Exists(openDreamClientDll))
        {
            Console.Error.WriteLine($"Error: OpenDreamClient.dll not found in {binDir}");
            return 1;
        }

        var alc = new ContentInspectionLoadContext(binDir, openDreamClientDll);

        // Exact assembly load sequence performed by OpenDreamClient on startup:
        //   1. GameController.RegisterReflection: Robust.Shared, Robust.Client
        //   2. manifest.yml modules: Robust.Client.WebView -> WebViewManager.PreInitialize
        //   3. ModLoader (assemblyPrefix: OpenDream): OpenDreamShared, OpenDreamClient
        var targetAssemblyNames = new[]
        {
            "Robust.Shared",
            "Robust.Client",
            "Robust.Client.WebView",
            "OpenDreamShared",
            "OpenDreamClient",
        };

        var loadedAssemblies = new List<Assembly>();
        var assemblyByName = new Dictionary<string, Assembly>(StringComparer.Ordinal);

        foreach (var asmName in targetAssemblyNames)
        {
            var dllPath = Path.Combine(binDir, asmName + ".dll");
            if (!File.Exists(dllPath))
            {
                if (asmName == "Robust.Client.WebView")
                {
                    Console.Error.WriteLine($"Warning: optional module {asmName}.dll not found in {binDir}, skipping.");
                    continue;
                }

                Console.Error.WriteLine($"Error: required assembly {dllPath} not found.");
                return 1;
            }

            var asm = alc.LoadFromAssemblyName(new AssemblyName(asmName));
            loadedAssemblies.Add(asm);
            assemblyByName[asmName] = asm;
        }

        var robustShared = assemblyByName["Robust.Shared"];
        var robustClient = assemblyByName["Robust.Client"];

        engineVersion ??= DetectEngineVersion(robustShared);

        // 1. Run the REAL ClientReflectionManager + LogManager + ComponentFactory.
        var (reflectionManager, logManager) = InitializeReflectionManager(robustShared, robustClient, loadedAssemblies);

        var (componentNetIds, componentNetIdsHash, allComponentStatesByComponent) =
            ExtractComponentNetIds(robustShared, reflectionManager, logManager, loadedAssemblies);

        // 2. Run the REAL NetSerializer.Serializer using the exact RobustSerializer.Initialize() sequence.
        var (serializerInstance, typeMap, serializerHash, netSerializerHelpers, getTypeSerializerMethod, customSerializers, netSerializableRootSet) =
            InitializeRobustNetSerializer(robustShared, reflectionManager, alc);

        // Verify no Client-only types crept into NetSerializable roots.
        foreach (var rootType in netSerializableRootSet)
        {
            var asmSimple = rootType.Assembly.GetName().Name ?? "";
            if (asmSimple.Contains("Client", StringComparison.Ordinal) ||
                asmSimple.Contains("Server", StringComparison.Ordinal))
            {
                throw new InvalidOperationException(
                    $"Unexpected non-shared [NetSerializable] root type: {rootType.FullName} in {asmSimple}");
            }
        }

        // 3. Extract all concrete NetMessage subclasses across the loaded assemblies.
        var netMessages = ExtractNetMessages(robustShared, loadedAssemblies);

        // 4. Build net_serializer_types table ordered by ascending TypeID.
        var netSerializerTypes = ExtractNetSerializerTypes(
            serializerInstance,
            typeMap,
            netSerializerHelpers,
            getTypeSerializerMethod,
            customSerializers,
            netSerializableRootSet);

        // 5. Enrich component_net_ids with state type IDs from NetSerializer.
        var stateTypeIdLookup = typeMap.ToDictionary(kv => kv.Key.FullName ?? kv.Key.Name, kv => kv.Value, StringComparer.Ordinal);
        foreach (var comp in componentNetIds.Values)
        {
            if (comp.StateType != null && stateTypeIdLookup.TryGetValue(comp.StateType, out var sid))
            {
                comp.StateTypeId = sid;
            }
        }

        // 6. Build explicit core_type_layouts for key wire structs/classes.
        var coreTypeLayouts = ExtractCoreTypeLayouts(
            serializerInstance,
            typeMap,
            loadedAssemblies,
            netSerializerHelpers,
            getTypeSerializerMethod,
            customSerializers);

        var schema = new WireSchemaDocument
        {
            SchemaVersion = 1,
            ForkId = forkId,
            EngineVersion = engineVersion,
            OpendreamCommit = opendreamCommit ?? "unknown",
            RobustToolboxCommit = robustCommit ?? "unknown",
            SerializerTypesHash = serializerHash,
            ComponentNetIdsHash = componentNetIdsHash,
            LoadedAssemblies = loadedAssemblies
                .Select(a => new LoadedAssemblyInfo
                {
                    Name = a.GetName().Name ?? "",
                    Version = a.GetName().Version?.ToString() ?? "",
                    InformationalVersion = a.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion,
                })
                .ToList(),
            Counts = new SchemaCounts
            {
                NetMessages = netMessages.Count,
                NetSerializerTypes = netSerializerTypes.Count,
                ComponentNetIds = componentNetIds.Count,
                CoreTypeLayouts = coreTypeLayouts.Count,
            },
            NetMessages = netMessages,
            ComponentNetIds = componentNetIds,
            NetSerializerTypes = netSerializerTypes,
            CoreTypeLayouts = coreTypeLayouts,
        };

        var outDir = Path.GetDirectoryName(outPath);
        if (!string.IsNullOrEmpty(outDir))
            Directory.CreateDirectory(outDir);

        var json = JsonSerializer.Serialize(schema, JsonOptions) + "\n";
        File.WriteAllText(outPath, json, new UTF8Encoding(encoderShouldEmitUTF8Identifier: false));

        Console.WriteLine($"Extracted OpenDream wire schema -> {outPath}");
        Console.WriteLine($"  engine_version       : {schema.EngineVersion}");
        Console.WriteLine($"  opendream_commit     : {schema.OpendreamCommit}");
        Console.WriteLine($"  serializer_hash      : {schema.SerializerTypesHash}");
        Console.WriteLine($"  component_net_hash   : {schema.ComponentNetIdsHash}");
        Console.WriteLine($"  net_messages         : {schema.Counts.NetMessages}");
        Console.WriteLine($"  net_serializer_types : {schema.Counts.NetSerializerTypes}");
        Console.WriteLine($"  component_net_ids    : {schema.Counts.ComponentNetIds}");
        Console.WriteLine($"  core_type_layouts    : {schema.Counts.CoreTypeLayouts}");

        return 0;
    }

    private static string RequireArg(string[] args, ref int i, string name)
    {
        if (i + 1 >= args.Length)
            throw new ArgumentException($"Missing value for {name}");
        return args[++i];
    }

    private static void PrintUsage()
    {
        Console.Error.WriteLine(
            "Usage: SchemaExtractor --bin-dir <Content.Client bin dir> --out <schema.json> " +
            "[--engine-version <ver>] [--opendream-commit <sha>] [--robust-commit <sha>] [--fork-id <id>]");
    }

    private static string DetectEngineVersion(Assembly robustShared)
    {
        var info = robustShared.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion;
        if (!string.IsNullOrWhiteSpace(info))
        {
            var plus = info.IndexOf('+');
            return plus > 0 ? info[..plus] : info;
        }

        var v = robustShared.GetName().Version;
        return v != null ? $"{v.Major}.{v.Minor}.{v.Build}" : "unknown";
    }

    private static (object reflectionManager, object logManager) InitializeReflectionManager(
        Assembly robustShared,
        Assembly robustClient,
        List<Assembly> loadedAssemblies)
    {
        var logManagerType = robustShared.GetType("Robust.Shared.Log.LogManager", throwOnError: true)!;
        var logManager = Activator.CreateInstance(logManagerType, nonPublic: true)
            ?? throw new InvalidOperationException("Failed to create LogManager");

        var reflType = robustClient.GetType("Robust.Client.Reflection.ClientReflectionManager", throwOnError: true)!;
        var reflectionManager = Activator.CreateInstance(reflType, nonPublic: true)
            ?? throw new InvalidOperationException("Failed to create ClientReflectionManager");

        // Inject private [Dependency] _logMan field on ReflectionManager base class.
        var logManField = reflType.BaseType!.GetField("_logMan", BindingFlags.Instance | BindingFlags.NonPublic)
            ?? throw new InvalidOperationException("Could not find ReflectionManager._logMan field");
        logManField.SetValue(reflectionManager, logManager);

        var loadAssembliesMethod = reflType.GetMethod(
            "LoadAssemblies",
            BindingFlags.Instance | BindingFlags.Public,
            binder: null,
            types: [typeof(IEnumerable<Assembly>)],
            modifiers: null)
            ?? throw new InvalidOperationException("Could not find LoadAssemblies(IEnumerable<Assembly>)");
        loadAssembliesMethod.Invoke(reflectionManager, [loadedAssemblies]);

        var initMethod = reflType.GetMethod("Initialize", BindingFlags.Instance | BindingFlags.Public)
            ?? throw new InvalidOperationException("Could not find ReflectionManager.Initialize()");
        initMethod.Invoke(reflectionManager, null);

        return (reflectionManager, logManager);
    }

    private static (
        Dictionary<string, ComponentNetIdInfo> netIds,
        string hashHex,
        Dictionary<string, List<string>> stateMap
    ) ExtractComponentNetIds(
        Assembly robustShared,
        object reflectionManager,
        object logManager,
        List<Assembly> loadedAssemblies)
    {
        var compFactoryType = robustShared.GetType("Robust.Shared.GameObjects.ComponentFactory", throwOnError: true)!;
        var ctors = compFactoryType.GetConstructors(BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic);
        var ctor = ctors.Single();
        var ctorParams = ctor.GetParameters();
        var args = new object?[ctorParams.Length];
        for (var i = 0; i < ctorParams.Length; i++)
        {
            var pt = ctorParams[i].ParameterType;
            if (pt.IsInstanceOfType(reflectionManager))
                args[i] = reflectionManager;
            else if (pt.IsInstanceOfType(logManager))
                args[i] = logManager;
            else
                args[i] = null;
        }

        var compFactory = ctor.Invoke(args);

        compFactoryType.GetMethod("DoAutoRegistrations", BindingFlags.Instance | BindingFlags.Public)!
            .Invoke(compFactory, null);
        compFactoryType.GetMethod("GenerateNetIds", BindingFlags.Instance | BindingFlags.Public)!
            .Invoke(compFactory, null);

        var getHashMethod = compFactoryType.GetMethod(
            "GetHash",
            BindingFlags.Instance | BindingFlags.Public,
            binder: null,
            types: [typeof(bool)],
            modifiers: null)!;
        var hashBytes = (byte[])getHashMethod.Invoke(compFactory, [true])!;
        var hashHex = Convert.ToHexString(hashBytes);

        // Discover all IComponentState / IComponentDeltaState types across loaded assemblies
        // so we can accurately associate each networked component with its state type(s).
        var iComponentStateType = robustShared.GetType("Robust.Shared.GameObjects.IComponentState", throwOnError: true)!;
        var iComponentDeltaStateType = robustShared.GetType("Robust.Shared.GameObjects.IComponentDeltaState", throwOnError: true)!;
        var autoGenStateAttrType = robustShared.GetType("Robust.Shared.Analyzers.AutoGenerateComponentStateAttribute", throwOnError: false);

        var allStateTypes = new List<Type>();
        foreach (var asm in loadedAssemblies)
        {
            foreach (var t in SafeGetTypes(asm))
            {
                if (t.IsAbstract || t.IsInterface)
                    continue;
                if (iComponentStateType.IsAssignableFrom(t))
                    allStateTypes.Add(t);
            }
        }

        var networkedComps = (IEnumerable)compFactoryType
            .GetProperty("NetworkedComponents", BindingFlags.Instance | BindingFlags.Public)!
            .GetValue(compFactory)!;

        var result = new Dictionary<string, ComponentNetIdInfo>(StringComparer.Ordinal);
        var stateMap = new Dictionary<string, List<string>>(StringComparer.Ordinal);

        foreach (var reg in networkedComps)
        {
            var regType = reg.GetType();
            var name = (string)regType.GetProperty("Name")!.GetValue(reg)!;
            var netIdObj = regType.GetProperty("NetID")!.GetValue(reg)!;
            var netId = Convert.ToUInt16(netIdObj);
            var compType = (Type)regType.GetProperty("Type")!.GetValue(reg)!;

            var hasAutoGen = autoGenStateAttrType != null &&
                (compType.IsDefined(autoGenStateAttrType, inherit: true) ||
                 (compType.BaseType != null && compType.BaseType.IsDefined(autoGenStateAttrType, inherit: true)));

            var (primaryState, allMatchedStates, deltaStates) = ResolveComponentStates(
                name,
                compType,
                allStateTypes,
                iComponentDeltaStateType);

            stateMap[name] = allMatchedStates;

            result[netId.ToString()] = new ComponentNetIdInfo
            {
                NetId = netId,
                Name = name,
                ComponentType = compType.FullName ?? compType.Name,
                Assembly = compType.Assembly.GetName().Name ?? "",
                AutoGeneratedState = hasAutoGen,
                StateType = primaryState,
                StateTypes = allMatchedStates.Count > 0 ? allMatchedStates : null,
                DeltaStateTypes = deltaStates.Count > 0 ? deltaStates : null,
            };
        }

        return (result, hashHex, stateMap);
    }

    private static (string? primaryState, List<string> allStates, List<string> deltaStates) ResolveComponentStates(
        string compName,
        Type compType,
        List<Type> allStateTypes,
        Type iComponentDeltaStateType)
    {
        var matched = new HashSet<Type>();

        // 1. Nested state types directly inside compType or any of its base types (e.g. SharedDMISpriteComponent+DMISpriteComponentState,
        //    AutoGenerateComponentState nested AutoState / DeltaState types).
        for (var cur = compType; cur != null && cur != typeof(object); cur = cur.BaseType)
        {
            foreach (var st in allStateTypes)
            {
                if (st.DeclaringType == cur)
                    matched.Add(st);
            }
        }

        // 2. Exact naming matches across loaded assemblies (e.g. MetaDataComponentState, TransformComponentState,
        //    MapGridComponentState, MapGridComponentDeltaState, FixtureManagerComponentState, etc.).
        var candidatePrefixes = new HashSet<string>(StringComparer.Ordinal)
        {
            compName + "Component",
            compName,
            compType.Name,
        };
        if (compType.BaseType != null && compType.BaseType != typeof(object))
            candidatePrefixes.Add(compType.BaseType.Name);

        // Known RobustToolbox non-standard state name prefixes.
        if (compName == "Fixtures")
            candidatePrefixes.Add("FixtureManagerComponent");
        else if (compName == "JointRelayTarget")
            candidatePrefixes.Add("JointRelayComponent");
        else if (compName == "UserInterface")
        {
            candidatePrefixes.Add("UserInterfaceActors");
            candidatePrefixes.Add("UserInterfaceStates");
        }

        foreach (var st in allStateTypes)
        {
            var simple = st.Name;
            foreach (var prefix in candidatePrefixes)
            {
                if (simple == prefix + "State" ||
                    simple == prefix + "DeltaState" ||
                    simple == prefix + "_AutoState" ||
                    simple.StartsWith(prefix + "_AutoState", StringComparison.Ordinal))
                {
                    matched.Add(st);
                }
            }
        }

        var deltaTypes = matched
            .Where(t => iComponentDeltaStateType.IsAssignableFrom(t))
            .OrderBy(t => t.FullName, StringComparer.Ordinal)
            .Select(t => t.FullName ?? t.Name)
            .ToList();

        var fullStates = matched
            .Where(t => !iComponentDeltaStateType.IsAssignableFrom(t))
            .OrderBy(t => t.FullName, StringComparer.Ordinal)
            .Select(t => t.FullName ?? t.Name)
            .ToList();

        var allNames = fullStates.Concat(deltaTypes).ToList();
        var primary = fullStates.FirstOrDefault() ?? deltaTypes.FirstOrDefault();

        return (primary, allNames, deltaTypes);
    }

    private static (
        object serializerInstance,
        Dictionary<Type, uint> typeMap,
        string sha256Hex,
        Type? netSerializerHelpers,
        MethodInfo? getTypeSerializerMethod,
        List<(string Name, object Instance, MethodInfo HandlesMethod)> customSerializers,
        HashSet<Type> netSerializableRootSet
    ) InitializeRobustNetSerializer(
        Assembly robustShared,
        object reflectionManager,
        ContentInspectionLoadContext alc)
    {
        var netSerAttrType = robustShared.GetType("Robust.Shared.Serialization.NetSerializableAttribute", throwOnError: true)!;
        var findTypesMethod = reflectionManager.GetType()
            .GetMethod("FindTypesWithAttribute", BindingFlags.Instance | BindingFlags.Public, binder: null, types: Type.EmptyTypes, modifiers: null)!
            .MakeGenericMethod(netSerAttrType);

        var rawTypes = ((IEnumerable<Type>)findTypesMethod.Invoke(reflectionManager, null)!)
            .OrderBy(x => x.FullName, StringComparer.InvariantCulture)
            .ToList();

        var rootSet = new HashSet<Type>(rawTypes);

        // Exact additions from RobustSerializer.Initialize():
        //   types.AddRange(AlwaysNetSerializable); // typeof(Vector2i)
        //   types.Add(typeof(System.Numerics.Vector2));
        var robustMaths = alc.LoadFromAssemblyName(new AssemblyName("Robust.Shared.Maths"));
        var vector2iType = robustMaths.GetType("Robust.Shared.Maths.Vector2i", throwOnError: true)!;
        rawTypes.Add(vector2iType);
        rawTypes.Add(typeof(System.Numerics.Vector2));

        var netSerAsm = alc.LoadFromAssemblyName(new AssemblyName("SpaceWizards.NetSerializer"));
        var serializerType = netSerAsm.GetType("NetSerializer.Serializer", throwOnError: true)!;
        var settingsType = netSerAsm.GetType("NetSerializer.Settings", throwOnError: true)!;
        var iTypeSerializerType = netSerAsm.GetType("NetSerializer.ITypeSerializer", throwOnError: true)!;
        var helpersType = netSerAsm.GetType("NetSerializer.Helpers", throwOnError: false);
        var getTypeSerializerMethod = serializerType.GetMethod(
            "GetTypeSerializer",
            BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic,
            binder: null,
            types: [typeof(Type)],
            modifiers: null);

        // Exact CustomTypeSerializers list from RobustSerializer.Initialize() (with FloatFlags == 0 as in OpenDreamClient):
        var customSerializerTypeNames = new[]
        {
            "Robust.Shared.Serialization.RobustMappedStringSerializer",
            "Robust.Shared.Serialization.NetMathSerializer",
            "Robust.Shared.Serialization.NetBitArraySerializer",
            "Robust.Shared.Serialization.NetComponentDeltaStateSerializer",
            "Robust.Shared.Serialization.NetFormattedStringSerializer",
            "Robust.Shared.Serialization.NetUnsafeFloatSerializer",
        };

        var customArray = Array.CreateInstance(iTypeSerializerType, customSerializerTypeNames.Length);
        var customSerializers = new List<(string Name, object Instance, MethodInfo HandlesMethod)>();
        var handlesMethod = iTypeSerializerType.GetMethod("Handles", [typeof(Type)])!;

        for (var i = 0; i < customSerializerTypeNames.Length; i++)
        {
            var csType = robustShared.GetType(customSerializerTypeNames[i], throwOnError: true)!;
            var instance = Activator.CreateInstance(csType, nonPublic: true)
                ?? throw new InvalidOperationException($"Failed to instantiate {customSerializerTypeNames[i]}");
            customArray.SetValue(instance, i);
            customSerializers.Add((csType.Name, instance, handlesMethod));
        }

        var settings = Activator.CreateInstance(settingsType)!;
        var customProp = settingsType.GetProperty("CustomTypeSerializers")
            ?? (MemberInfo?)settingsType.GetField("CustomTypeSerializers")
            ?? throw new InvalidOperationException("Could not locate Settings.CustomTypeSerializers");
        if (customProp is PropertyInfo pi)
            pi.SetValue(settings, customArray);
        else if (customProp is FieldInfo fi)
            fi.SetValue(settings, customArray);

        var serializer = Activator.CreateInstance(serializerType, [rawTypes, settings])
            ?? throw new InvalidOperationException("Failed to construct NetSerializer.Serializer");

        var typeMap = (Dictionary<Type, uint>)serializerType.GetMethod("GetTypeMap")!.Invoke(serializer, null)!;
        var sha256 = (string)serializerType.GetMethod("GetSHA256")!.Invoke(serializer, null)!;

        return (serializer, typeMap, sha256, helpersType, getTypeSerializerMethod, customSerializers, rootSet);
    }

    private static List<NetMessageInfo> ExtractNetMessages(Assembly robustShared, List<Assembly> loadedAssemblies)
    {
        var netMessageBaseType = robustShared.GetType("Robust.Shared.Network.NetMessage", throwOnError: true)!;
        var msgNameProp = netMessageBaseType.GetProperty("MsgName", BindingFlags.Instance | BindingFlags.Public)!;
        var msgGroupProp = netMessageBaseType.GetProperty("MsgGroup", BindingFlags.Instance | BindingFlags.Public)!;
        var deliveryProp = netMessageBaseType.GetProperty("DeliveryMethod", BindingFlags.Instance | BindingFlags.Public)!;
        var seqChanProp = netMessageBaseType.GetProperty("SequenceChannel", BindingFlags.Instance | BindingFlags.Public)!;

        var results = new List<NetMessageInfo>();
        var seenTypes = new HashSet<Type>();

        foreach (var asm in loadedAssemblies)
        {
            foreach (var t in SafeGetTypes(asm))
            {
                if (t.IsAbstract || !netMessageBaseType.IsAssignableFrom(t) || !seenTypes.Add(t))
                    continue;

                object? instance = null;
                try
                {
                    var ctor = t.GetConstructor(
                        BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic,
                        binder: null,
                        types: Type.EmptyTypes,
                        modifiers: null);
                    instance = ctor != null
                        ? ctor.Invoke(null)
                        : RuntimeHelpers.GetUninitializedObject(t);
                }
                catch
                {
                    instance = RuntimeHelpers.GetUninitializedObject(t);
                }

                var msgName = SafeGetProp<string>(() => (string?)msgNameProp.GetValue(instance)) ?? t.Name;
                var msgGroupObj = SafeGetProp<object>(() => msgGroupProp.GetValue(instance));
                var msgGroupName = msgGroupObj?.ToString() ?? "Unknown";
                byte? msgGroupId = msgGroupObj != null ? Convert.ToByte(msgGroupObj) : null;

                var deliveryObj = SafeGetProp<object>(() => deliveryProp.GetValue(instance));
                var deliveryName = deliveryObj?.ToString();
                byte? deliveryId = deliveryObj != null ? Convert.ToByte(deliveryObj) : null;

                var seqChan = SafeGetProp<int?>(() => (int?)seqChanProp.GetValue(instance)) ?? 0;

                results.Add(new NetMessageInfo
                {
                    MsgName = msgName,
                    ClassName = t.Name,
                    FullName = t.FullName ?? t.Name,
                    Assembly = t.Assembly.GetName().Name ?? "",
                    MsgGroup = msgGroupName,
                    MsgGroupId = msgGroupId,
                    DeliveryMethod = deliveryName,
                    DeliveryMethodId = deliveryId,
                    SequenceChannel = seqChan,
                    IsHandshakeRaw = string.IsNullOrEmpty(msgName),
                    IsPublic = t.IsPublic,
                });
            }
        }

        results.Sort((a, b) =>
        {
            var cmp = string.Compare(a.MsgName, b.MsgName, StringComparison.Ordinal);
            return cmp != 0 ? cmp : string.Compare(a.FullName, b.FullName, StringComparison.Ordinal);
        });

        return results;
    }

    private static Dictionary<string, NetSerializerTypeInfo> ExtractNetSerializerTypes(
        object serializerInstance,
        Dictionary<Type, uint> typeMap,
        Type? netSerializerHelpers,
        MethodInfo? getTypeSerializerMethod,
        List<(string Name, object Instance, MethodInfo HandlesMethod)> customSerializers,
        HashSet<Type> netSerializableRootSet)
    {
        var ordered = typeMap.OrderBy(kv => kv.Value).ToList();
        var result = new Dictionary<string, NetSerializerTypeInfo>(ordered.Count, StringComparer.Ordinal);

        foreach (var (type, typeId) in ordered)
        {
            var serializerKind = ClassifySerializerKind(serializerInstance, type, getTypeSerializerMethod, customSerializers);
            var fields = ExtractSerializedFields(type, serializerKind, netSerializerHelpers, typeMap);
            var (elemType, elemTypeId, keyType, keyTypeId, valType, valTypeId) = ExtractContainerTypeArgs(type, typeMap);

            result[typeId.ToString()] = new NetSerializerTypeInfo
            {
                TypeId = typeId,
                FullName = FormatTypeName(type),
                Assembly = type.Assembly.GetName().Name ?? "",
                BaseType = type.BaseType != null && type.BaseType != typeof(object) && type.BaseType != typeof(ValueType)
                    ? FormatTypeName(type.BaseType)
                    : null,
                IsValueType = type.IsValueType,
                IsSealed = type.IsSealed,
                IsEnum = type.IsEnum,
                UnderlyingType = type.IsEnum ? FormatTypeName(Enum.GetUnderlyingType(type)) : null,
                SerializerKind = serializerKind,
                IsNetSerializableRoot = netSerializableRootSet.Contains(type),
                ElementType = elemType,
                ElementTypeId = elemTypeId,
                KeyType = keyType,
                KeyTypeId = keyTypeId,
                ValueType = valType,
                ValueTypeId = valTypeId,
                Fields = fields,
            };
        }

        return result;
    }

    private static (
        string? ElementType,
        uint? ElementTypeId,
        string? KeyType,
        uint? KeyTypeId,
        string? ValueType,
        uint? ValueTypeId
    ) ExtractContainerTypeArgs(Type type, Dictionary<Type, uint> typeMap)
    {
        if (type.IsArray && type.GetElementType() is { } arrElem)
        {
            return (FormatTypeName(arrElem), typeMap.TryGetValue(arrElem, out var id) ? id : null, null, null, null, null);
        }

        if (type.IsGenericType && !type.IsGenericTypeDefinition)
        {
            var def = type.GetGenericTypeDefinition();
            var args = type.GetGenericArguments();
            if (def == typeof(Dictionary<,>) && args.Length == 2)
            {
                return (
                    null,
                    null,
                    FormatTypeName(args[0]),
                    typeMap.TryGetValue(args[0], out var kid) ? kid : null,
                    FormatTypeName(args[1]),
                    typeMap.TryGetValue(args[1], out var vid) ? vid : null);
            }

            if (args.Length == 1 &&
                (def == typeof(List<>) ||
                 def == typeof(HashSet<>) ||
                 def == typeof(Nullable<>) ||
                 def == typeof(LinkedList<>) ||
                 def.FullName == "NetSerializer.NetListAsArray`1" ||
                 def.FullName == "System.Collections.Immutable.ImmutableArray`1"))
            {
                return (FormatTypeName(args[0]), typeMap.TryGetValue(args[0], out var eid) ? eid : null, null, null, null, null);
            }
        }

        return (null, null, null, null, null, null);
    }

    private static Dictionary<string, CoreTypeLayoutInfo> ExtractCoreTypeLayouts(
        object serializerInstance,
        Dictionary<Type, uint> typeMap,
        List<Assembly> loadedAssemblies,
        Type? netSerializerHelpers,
        MethodInfo? getTypeSerializerMethod,
        List<(string Name, object Instance, MethodInfo HandlesMethod)> customSerializers)
    {
        // Key wire types required by crates/dmrun-ss14/ (both RobustToolbox core and OpenDreamShared).
        var targetSimpleNames = new HashSet<string>(StringComparer.Ordinal)
        {
            // RobustToolbox core state & ECS wire types
            "GameState",
            "EntityState",
            "ComponentChange",
            "PlayerState",
            "SessionState",
            "MetaDataComponentState",
            "TransformComponentState",
            "TransformComponentDeltaState",
            "MapComponentState",
            "MapGridComponentState",
            "MapGridComponentDeltaState",
            "ChunkDatum",
            "Tile",
            "TileDef",
            "NetEntity",
            "MapId",
            "GameTick",
            "EntityCoordinates",
            "Angle",
            "Color",
            "Vector2",
            "Vector2i",
            "Box2",
            "Box2i",
            "Matrix3x2",
            "EyeComponentState",
            "EyeComponentDeltaState",

            // OpenDreamShared component states, appearances, events, verbs, input, filters
            "DMISpriteComponentState",
            "DreamMobSightComponentState",
            "DreamParticlesComponentState",
            "NewAppearancesEvent",
            "RemoveAppearancesEvent",
            "AtomClickedEvent",
            "AtomDraggedEvent",
            "StatClickedEvent",
            "MouseEnteredEvent",
            "MouseExitedEvent",
            "MouseMoveEvent",
            "ClickParams",
            "ClientObjectReference",
            "ExecuteVerbEvent",
            "AllVerbsEvent",
            "RegisterVerbEvent",
            "UpdateClientVerbsEvent",
            "RegisterRepeatVerbEvent",
            "UnregisterRepeatVerbEvent",
            "VerbInfo",
            "VerbArg",
            "AddScreenObjectEvent",
            "RemoveScreenObjectEvent",
            "AddClientImageEvent",
            "RemoveClientImageEvent",
            "FlickEvent",
            "AnimationEvent",
            "ColorMatrix",
            "ViewRange",
            "ScreenLocation",
            "DreamFilter",
            "SessionStatus",
            "SightFlags",
            "AnimationEasing",
            "AnimationFlags",
            "AtomDirection",
            "VerbAccessibility",
        };

        var matchedTypes = new HashSet<Type>();

        // Scan all NetSerializer types first.
        foreach (var t in typeMap.Keys)
        {
            if (targetSimpleNames.Contains(t.Name) || IsDreamFilterType(t))
                matchedTypes.Add(t);
        }

        // Also scan loaded assemblies for any core types that might be value types/non-root/abstract base (e.g. DreamFilter, Tile, PlayerState).
        foreach (var asm in loadedAssemblies)
        {
            foreach (var t in SafeGetTypes(asm))
            {
                if (t.ContainsGenericParameters)
                    continue;
                if (targetSimpleNames.Contains(t.Name) || IsDreamFilterType(t))
                {
                    // Avoid OpenDreamShared.Dream.ViewAlgorithm+Tile colliding with Robust.Shared.Map.Tile.
                    if (t.Name == "Tile" && t.FullName != "Robust.Shared.Map.Tile")
                        continue;
                    matchedTypes.Add(t);
                }
            }
        }

        var ordered = matchedTypes
            .OrderBy(t => t.Name, StringComparer.Ordinal)
            .ThenBy(t => t.FullName, StringComparer.Ordinal)
            .ToList();

        var layouts = new Dictionary<string, CoreTypeLayoutInfo>(StringComparer.Ordinal);
        var usedKeys = new HashSet<string>(StringComparer.Ordinal);

        foreach (var t in ordered)
        {
            var key = usedKeys.Add(t.Name) ? t.Name : FormatTypeName(t);
            var serializerKind = ClassifySerializerKind(serializerInstance, t, getTypeSerializerMethod, customSerializers);
            var fields = ExtractSerializedFields(t, serializerKind, netSerializerHelpers, typeMap);

            Dictionary<string, long>? enumValues = null;
            if (t.IsEnum)
            {
                enumValues = new Dictionary<string, long>(StringComparer.Ordinal);
                foreach (var name in Enum.GetNames(t))
                {
                    var val = Enum.Parse(t, name);
                    enumValues[name] = Convert.ToInt64(val);
                }
            }

            layouts[key] = new CoreTypeLayoutInfo
            {
                TypeId = typeMap.TryGetValue(t, out var tid) ? tid : null,
                FullName = FormatTypeName(t),
                Assembly = t.Assembly.GetName().Name ?? "",
                BaseType = t.BaseType != null && t.BaseType != typeof(object) && t.BaseType != typeof(ValueType)
                    ? FormatTypeName(t.BaseType)
                    : null,
                IsAbstract = t.IsAbstract,
                IsValueType = t.IsValueType,
                IsSealed = t.IsSealed,
                IsEnum = t.IsEnum,
                UnderlyingType = t.IsEnum ? FormatTypeName(Enum.GetUnderlyingType(t)) : null,
                EnumValues = enumValues,
                SerializerKind = serializerKind,
                Fields = fields,
            };
        }

        return layouts;
    }

    private static bool IsDreamFilterType(Type t)
    {
        for (var cur = t; cur != null && cur != typeof(object); cur = cur.BaseType)
        {
            if (cur.Name == "DreamFilter")
                return true;
        }
        return false;
    }

    private static string ClassifySerializerKind(
        object serializerInstance,
        Type type,
        MethodInfo? getTypeSerializerMethod,
        List<(string Name, object Instance, MethodInfo HandlesMethod)> customSerializers)
    {
        // Ask the real NetSerializer.Serializer instance directly which ITypeSerializer handles this type.
        if (getTypeSerializerMethod != null && !type.IsInterface)
        {
            try
            {
                var ts = getTypeSerializerMethod.Invoke(serializerInstance, [type]);
                if (ts != null)
                    return ts.GetType().Name;
            }
            catch
            {
                // Abstract base types not directly registered in NetSerializer may throw; fall through.
            }
        }

        if (type == typeof(object))
            return "ObjectSerializer";

        foreach (var (name, instance, handlesMethod) in customSerializers)
        {
            if ((bool)handlesMethod.Invoke(instance, [type])!)
                return name;
        }

        if (type.IsEnum)
            return "EnumSerializer";
        if (type.IsArray)
            return "ArraySerializer";
        if (IsNetSerializerPrimitive(type))
            return "PrimitivesSerializer";
        if (type.IsGenericType)
        {
            var def = type.GetGenericTypeDefinition();
            if (def == typeof(Dictionary<,>))
                return "DictionarySerializer";
            if (def == typeof(HashSet<>))
                return "HashSetSerializer";
            if (def == typeof(Nullable<>))
                return "NullableSerializer";
            if (def.FullName == "NetSerializer.NetListAsArray`1")
                return "NetListAsArraySerializer";
        }

        return "GenericSerializer";
    }

    private static bool IsNetSerializerPrimitive(Type type)
    {
        return type == typeof(bool)
            || type == typeof(byte)
            || type == typeof(sbyte)
            || type == typeof(char)
            || type == typeof(ushort)
            || type == typeof(short)
            || type == typeof(uint)
            || type == typeof(int)
            || type == typeof(ulong)
            || type == typeof(long)
            || type == typeof(float)
            || type == typeof(double)
            || type == typeof(decimal)
            || type == typeof(DateTime)
            || type == typeof(DateTimeOffset)
            || type == typeof(TimeSpan)
            || type == typeof(Guid)
            || type == typeof(Half)
            || type == typeof(string)
            || type == typeof(byte[]);
    }

    private static List<SerializedFieldInfo> ExtractSerializedFields(
        Type type,
        string serializerKind,
        Type? netSerializerHelpers,
        Dictionary<Type, uint> typeMap)
    {
        if (type.IsEnum || type.IsArray || type.IsInterface)
            return [];

        if (serializerKind == "NetComponentDeltaStateSerializer")
        {
            // Exact field order from NetComponentDeltaStateSerializer.GetDeltaFields:
            // Ordered by NetworkedDeltaFieldAttribute.Index after the ulong ChangedFields mask.
            var deltaFields = new List<(int Index, FieldInfo Field)>();
            foreach (var f in type.GetFields(BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance))
            {
                var attr = f.GetCustomAttributes(inherit: false)
                    .FirstOrDefault(a => a.GetType().Name == "NetworkedDeltaFieldAttribute");
                if (attr != null)
                {
                    var idxProp = attr.GetType().GetProperty("Index")!;
                    var idx = Convert.ToInt32(idxProp.GetValue(attr)!);
                    deltaFields.Add((idx, f));
                }
            }

            deltaFields.Sort((a, b) => a.Index.CompareTo(b.Index));
            return deltaFields
                .Select((entry, order) => new SerializedFieldInfo
                {
                    Order = order,
                    Name = entry.Field.Name,
                    TypeName = FormatTypeName(entry.Field.FieldType),
                    TypeId = typeMap.TryGetValue(entry.Field.FieldType, out var ftid) ? ftid : null,
                    DeclaringType = FormatTypeName(entry.Field.DeclaringType ?? type),
                    IsValueType = entry.Field.FieldType.IsValueType,
                    IsSealed = entry.Field.FieldType.IsSealed,
                    DeltaFieldIndex = entry.Index,
                })
                .ToList();
        }

        // Only GenericSerializer serializes reflected instance fields (base-to-derived, StringComparer.Ordinal).
        // Specialized serializers (HashSetSerializer, DictionarySerializer, NetListAsArraySerializer,
        // NullableSerializer, PrimitivesSerializer, NetMathSerializer, RobustMappedStringSerializer, etc.)
        // have their own dedicated wire encoding rather than raw CLR field serialization.
        if (serializerKind != "GenericSerializer")
            return [];

        // Use NetSerializer.Helpers.GetFieldInfos(type) directly if available, and cross-check
        // against clean base-to-derived StringComparer.Ordinal field discovery.
        List<FieldInfo> fields;
        var helperMethod = netSerializerHelpers?.GetMethod(
            "GetFieldInfos",
            BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static,
            binder: null,
            types: [typeof(Type)],
            modifiers: null);

        if (helperMethod != null)
        {
            fields = ((IEnumerable<FieldInfo>)helperMethod.Invoke(null, [type])!).ToList();
        }
        else
        {
            fields = GetNetSerializerFieldsFallback(type);
        }

        var output = new List<SerializedFieldInfo>(fields.Count);
        for (var i = 0; i < fields.Count; i++)
        {
            var f = fields[i];
            output.Add(new SerializedFieldInfo
            {
                Order = i,
                Name = f.Name,
                TypeName = FormatTypeName(f.FieldType),
                TypeId = typeMap.TryGetValue(f.FieldType, out var ftid) ? ftid : null,
                DeclaringType = FormatTypeName(f.DeclaringType ?? type),
                IsValueType = f.FieldType.IsValueType,
                IsSealed = f.FieldType.IsSealed,
            });
        }

        return output;
    }

    private static List<FieldInfo> GetNetSerializerFieldsFallback(Type type)
    {
        var chain = new List<Type>();
        for (var cur = type; cur != null && cur != typeof(object) && cur != typeof(ValueType); cur = cur.BaseType)
            chain.Add(cur);
        chain.Reverse();

        var result = new List<FieldInfo>();
        foreach (var t in chain)
        {
            var declared = t.GetFields(BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance | BindingFlags.DeclaredOnly)
                .Where(f => !f.IsDefined(typeof(NonSerializedAttribute), inherit: false))
                .OrderBy(f => f.Name, StringComparer.Ordinal);
            result.AddRange(declared);
        }
        return result;
    }

    private static string FormatTypeName(Type type)
    {
        if (type.IsByRef)
            return FormatTypeName(type.GetElementType()!) + "&";
        if (type.IsArray)
            return FormatTypeName(type.GetElementType()!) + "[" + new string(',', type.GetArrayRank() - 1) + "]";
        if (type.IsGenericType && !type.IsGenericTypeDefinition)
        {
            var def = type.GetGenericTypeDefinition();
            var defName = def.FullName ?? def.Name;
            var tick = defName.IndexOf('`');
            if (tick > 0)
                defName = defName[..tick];
            var args = string.Join(", ", type.GetGenericArguments().Select(FormatTypeName));
            return $"{defName}<{args}>";
        }
        return type.FullName ?? type.Name;
    }

    private static IEnumerable<Type> SafeGetTypes(Assembly asm)
    {
        try
        {
            return asm.GetTypes();
        }
        catch (ReflectionTypeLoadException ex)
        {
            return ex.Types.Where(t => t != null)!;
        }
    }

    private static T? SafeGetProp<T>(Func<T?> getter)
    {
        try
        {
            return getter();
        }
        catch
        {
            return default;
        }
    }
}

internal sealed class ContentInspectionLoadContext : AssemblyLoadContext
{
    private readonly string _binDir;
    private readonly AssemblyDependencyResolver _resolver;
    private readonly Dictionary<string, string> _depsAssemblyPaths;
    private readonly Dictionary<string, string> _depsNativePaths;

    public ContentInspectionLoadContext(string binDir, string mainAssemblyPath)
        : base("OpenDreamSchemaInspection", isCollectible: false)
    {
        _binDir = binDir;
        _resolver = new AssemblyDependencyResolver(mainAssemblyPath);
        (_depsAssemblyPaths, _depsNativePaths) = BuildDepsIndex(binDir);
    }

    private static (Dictionary<string, string> Managed, Dictionary<string, string> Native) BuildDepsIndex(string binDir)
    {
        var managed = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        var native = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);

        var nugetRoot = Environment.GetEnvironmentVariable("NUGET_PACKAGES");
        if (string.IsNullOrWhiteSpace(nugetRoot))
        {
            var home = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
            nugetRoot = Path.Combine(home, ".nuget", "packages");
        }

        foreach (var depsFile in new[] { "OpenDreamClient.deps.json", "Robust.Client.deps.json", "Robust.Client.WebView.deps.json" })
        {
            var depsPath = Path.Combine(binDir, depsFile);
            if (!File.Exists(depsPath))
                continue;

            using var doc = JsonDocument.Parse(File.ReadAllText(depsPath));
            var root = doc.RootElement;
            if (!root.TryGetProperty("targets", out var targets) || !root.TryGetProperty("libraries", out var libraries))
                continue;

            var libPaths = new Dictionary<string, string>(StringComparer.Ordinal);
            foreach (var lib in libraries.EnumerateObject())
            {
                if (lib.Value.TryGetProperty("path", out var pathElem) && pathElem.GetString() is { } p)
                    libPaths[lib.Name] = p;
            }

            foreach (var target in targets.EnumerateObject())
            {
                foreach (var pkg in target.Value.EnumerateObject())
                {
                    if (!libPaths.TryGetValue(pkg.Name, out var pkgRelPath))
                        continue;

                    if (pkg.Value.TryGetProperty("runtime", out var runtime))
                    {
                        foreach (var rt in runtime.EnumerateObject())
                        {
                            var full = Path.Combine(nugetRoot, pkgRelPath, rt.Name.Replace('/', Path.DirectorySeparatorChar));
                            if (File.Exists(full))
                            {
                                var asmSimple = Path.GetFileNameWithoutExtension(full);
                                managed.TryAdd(asmSimple, full);
                            }
                        }
                    }

                    if (pkg.Value.TryGetProperty("native", out var nativeObj))
                    {
                        foreach (var nat in nativeObj.EnumerateObject())
                        {
                            var full = Path.Combine(nugetRoot, pkgRelPath, nat.Name.Replace('/', Path.DirectorySeparatorChar));
                            if (File.Exists(full))
                            {
                                var fileName = Path.GetFileName(full);
                                native.TryAdd(fileName, full);
                                native.TryAdd(Path.GetFileNameWithoutExtension(full), full);
                            }
                        }
                    }
                }
            }
        }

        return (managed, native);
    }

    protected override Assembly? Load(AssemblyName assemblyName)
    {
        var simple = assemblyName.Name;
        if (string.IsNullOrEmpty(simple))
            return null;

        // Keep BCL / System.* in default ALC so core types (object, string, Vector2, etc.) match identity.
        if (simple == "System.Private.CoreLib" ||
            simple == "mscorlib" ||
            simple == "netstandard" ||
            simple == "System.Runtime" ||
            simple.StartsWith("System.", StringComparison.Ordinal))
        {
            try
            {
                return Default.LoadFromAssemblyName(assemblyName);
            }
            catch
            {
                // Fall through to local/NuGet deps for out-of-band System.* packages (e.g. System.Management).
            }
        }

        var localPath = Path.Combine(_binDir, simple + ".dll");
        if (File.Exists(localPath))
            return LoadFromAssemblyPath(localPath);

        if (_depsAssemblyPaths.TryGetValue(simple, out var nugetPath) && File.Exists(nugetPath))
            return LoadFromAssemblyPath(nugetPath);

        var resolved = _resolver.ResolveAssemblyToPath(assemblyName);
        if (resolved != null && File.Exists(resolved))
            return LoadFromAssemblyPath(resolved);

        return null;
    }

    protected override IntPtr LoadUnmanagedDll(string unmanagedDllName)
    {
        if (_depsNativePaths.TryGetValue(unmanagedDllName, out var natPath) && File.Exists(natPath))
            return LoadUnmanagedDllFromPath(natPath);

        var resolved = _resolver.ResolveUnmanagedDllToPath(unmanagedDllName);
        if (resolved != null)
            return LoadUnmanagedDllFromPath(resolved);
        return IntPtr.Zero;
    }
}

internal sealed class WireSchemaDocument
{
    [JsonPropertyName("schema_version")]
    public int SchemaVersion { get; set; }

    [JsonPropertyName("fork_id")]
    public string ForkId { get; set; } = "";

    [JsonPropertyName("engine_version")]
    public string EngineVersion { get; set; } = "";

    [JsonPropertyName("opendream_commit")]
    public string OpendreamCommit { get; set; } = "";

    [JsonPropertyName("robust_toolbox_commit")]
    public string RobustToolboxCommit { get; set; } = "";

    [JsonPropertyName("serializer_types_hash")]
    public string SerializerTypesHash { get; set; } = "";

    [JsonPropertyName("component_net_ids_hash")]
    public string ComponentNetIdsHash { get; set; } = "";

    [JsonPropertyName("loaded_assemblies")]
    public List<LoadedAssemblyInfo> LoadedAssemblies { get; set; } = [];

    [JsonPropertyName("counts")]
    public SchemaCounts Counts { get; set; } = new();

    [JsonPropertyName("net_messages")]
    public List<NetMessageInfo> NetMessages { get; set; } = [];

    [JsonPropertyName("component_net_ids")]
    public Dictionary<string, ComponentNetIdInfo> ComponentNetIds { get; set; } = [];

    [JsonPropertyName("net_serializer_types")]
    public Dictionary<string, NetSerializerTypeInfo> NetSerializerTypes { get; set; } = [];

    [JsonPropertyName("core_type_layouts")]
    public Dictionary<string, CoreTypeLayoutInfo> CoreTypeLayouts { get; set; } = [];
}

internal sealed class LoadedAssemblyInfo
{
    [JsonPropertyName("name")]
    public string Name { get; set; } = "";

    [JsonPropertyName("version")]
    public string Version { get; set; } = "";

    [JsonPropertyName("informational_version")]
    public string? InformationalVersion { get; set; }
}

internal sealed class SchemaCounts
{
    [JsonPropertyName("net_messages")]
    public int NetMessages { get; set; }

    [JsonPropertyName("net_serializer_types")]
    public int NetSerializerTypes { get; set; }

    [JsonPropertyName("component_net_ids")]
    public int ComponentNetIds { get; set; }

    [JsonPropertyName("core_type_layouts")]
    public int CoreTypeLayouts { get; set; }
}

internal sealed class NetMessageInfo
{
    [JsonPropertyName("msg_name")]
    public string MsgName { get; set; } = "";

    [JsonPropertyName("class_name")]
    public string ClassName { get; set; } = "";

    [JsonPropertyName("full_name")]
    public string FullName { get; set; } = "";

    [JsonPropertyName("assembly")]
    public string Assembly { get; set; } = "";

    [JsonPropertyName("msg_group")]
    public string MsgGroup { get; set; } = "";

    [JsonPropertyName("msg_group_id")]
    public byte? MsgGroupId { get; set; }

    [JsonPropertyName("delivery_method")]
    public string? DeliveryMethod { get; set; }

    [JsonPropertyName("delivery_method_id")]
    public byte? DeliveryMethodId { get; set; }

    [JsonPropertyName("sequence_channel")]
    public int SequenceChannel { get; set; }

    [JsonPropertyName("is_handshake_raw")]
    public bool IsHandshakeRaw { get; set; }

    [JsonPropertyName("is_public")]
    public bool IsPublic { get; set; }
}

internal sealed class ComponentNetIdInfo
{
    [JsonPropertyName("net_id")]
    public ushort NetId { get; set; }

    [JsonPropertyName("name")]
    public string Name { get; set; } = "";

    [JsonPropertyName("component_type")]
    public string ComponentType { get; set; } = "";

    [JsonPropertyName("assembly")]
    public string Assembly { get; set; } = "";

    [JsonPropertyName("auto_generated_state")]
    public bool AutoGeneratedState { get; set; }

    [JsonPropertyName("state_type")]
    public string? StateType { get; set; }

    [JsonPropertyName("state_type_id")]
    public uint? StateTypeId { get; set; }

    [JsonPropertyName("state_types")]
    public List<string>? StateTypes { get; set; }

    [JsonPropertyName("delta_state_types")]
    public List<string>? DeltaStateTypes { get; set; }
}

internal sealed class NetSerializerTypeInfo
{
    [JsonPropertyName("type_id")]
    public uint TypeId { get; set; }

    [JsonPropertyName("full_name")]
    public string FullName { get; set; } = "";

    [JsonPropertyName("assembly")]
    public string Assembly { get; set; } = "";

    [JsonPropertyName("base_type")]
    public string? BaseType { get; set; }

    [JsonPropertyName("is_value_type")]
    public bool IsValueType { get; set; }

    [JsonPropertyName("is_sealed")]
    public bool IsSealed { get; set; }

    [JsonPropertyName("is_enum")]
    public bool IsEnum { get; set; }

    [JsonPropertyName("underlying_type")]
    public string? UnderlyingType { get; set; }

    [JsonPropertyName("serializer_kind")]
    public string SerializerKind { get; set; } = "";

    [JsonPropertyName("is_net_serializable_root")]
    public bool IsNetSerializableRoot { get; set; }

    [JsonPropertyName("element_type")]
    public string? ElementType { get; set; }

    [JsonPropertyName("element_type_id")]
    public uint? ElementTypeId { get; set; }

    [JsonPropertyName("key_type")]
    public string? KeyType { get; set; }

    [JsonPropertyName("key_type_id")]
    public uint? KeyTypeId { get; set; }

    [JsonPropertyName("value_type")]
    public string? ValueType { get; set; }

    [JsonPropertyName("value_type_id")]
    public uint? ValueTypeId { get; set; }

    [JsonPropertyName("fields")]
    public List<SerializedFieldInfo> Fields { get; set; } = [];
}

internal sealed class CoreTypeLayoutInfo
{
    [JsonPropertyName("type_id")]
    public uint? TypeId { get; set; }

    [JsonPropertyName("full_name")]
    public string FullName { get; set; } = "";

    [JsonPropertyName("assembly")]
    public string Assembly { get; set; } = "";

    [JsonPropertyName("base_type")]
    public string? BaseType { get; set; }

    [JsonPropertyName("is_abstract")]
    public bool IsAbstract { get; set; }

    [JsonPropertyName("is_value_type")]
    public bool IsValueType { get; set; }

    [JsonPropertyName("is_sealed")]
    public bool IsSealed { get; set; }

    [JsonPropertyName("is_enum")]
    public bool IsEnum { get; set; }

    [JsonPropertyName("underlying_type")]
    public string? UnderlyingType { get; set; }

    [JsonPropertyName("enum_values")]
    public Dictionary<string, long>? EnumValues { get; set; }

    [JsonPropertyName("serializer_kind")]
    public string SerializerKind { get; set; } = "";

    [JsonPropertyName("fields")]
    public List<SerializedFieldInfo> Fields { get; set; } = [];
}

internal sealed class SerializedFieldInfo
{
    [JsonPropertyName("order")]
    public int Order { get; set; }

    [JsonPropertyName("name")]
    public string Name { get; set; } = "";

    [JsonPropertyName("type_name")]
    public string TypeName { get; set; } = "";

    [JsonPropertyName("type_id")]
    public uint? TypeId { get; set; }

    [JsonPropertyName("declaring_type")]
    public string DeclaringType { get; set; } = "";

    [JsonPropertyName("is_value_type")]
    public bool IsValueType { get; set; }

    [JsonPropertyName("is_sealed")]
    public bool IsSealed { get; set; }

    [JsonPropertyName("delta_field_index")]
    public int? DeltaFieldIndex { get; set; }
}
