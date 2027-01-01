// Public BYONDAPI callbacks and classic C-ABI calls for an isolated extension.
#include <byondapi.h>
#include <nlohmann/json.hpp>
#include <algorithm>
#include <array>
#include <cstdio>
#include <cstring>
#include <deque>
#include <functional>
#include <future>
#include <iostream>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>
#include <thread>
#include <unordered_map>
#include <vector>
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <io.h>
#include <fcntl.h>
#include <process.h>
#else
#include <dlfcn.h>
#include <unistd.h>
#endif

using json = nlohmann::json;
using V = CByondValue;
static_assert(sizeof(V) == 8);
static_assert(sizeof(CByondXYZ) == 8 && sizeof(CByondPixLoc) == 12);
static FILE *channel;
#ifdef _WIN32
static HMODULE library;
#else
static void *library;
#endif
static thread_local std::string last_error;
static std::thread::id main_thread;
static std::mutex channel_mutex, strings_mutex, jobs_mutex;
static std::deque<std::function<void()>> jobs;
static bool persistent_results;
struct ResultRefs {
    explicit ResultRefs(bool persistent) : previous(persistent_results) {
        persistent_results = persistent;
    }
    ~ResultRefs() { persistent_results = previous; }
    bool previous;
};
static std::unordered_map<std::string,u4c> strings;
static std::vector<std::string> names;
static u4c intern(std::string const& s) {
    std::lock_guard<std::mutex> lock(strings_mutex);
    auto i = strings.find(s);
    if (i != strings.end()) return i->second;
    auto id = names.size();
    names.push_back(s);
    strings.emplace(s, id);
    return id;
}
static std::string string_at(u4c id) {
    std::lock_guard<std::mutex> lock(strings_mutex);
    return names.at(id);
}
static bool lookup_string(u4c id, std::string& name) {
    std::lock_guard<std::mutex> lock(strings_mutex);
    if (id >= names.size()) {
        last_error = "unknown string id";
        return false;
    }
    name = names[id];
    return true;
}
static V unpack(json const& j) {
    V v{};
    v.type = j.at(0).get<unsigned>();
    if (v.type == 6) v.data.ref = intern(j.at(1).get<std::string>());
    else v.data.ref = j.at(1).get<u4c>();
    return v;
}
static json pack(V v) {
    if (v.type == 6) return {6, string_at(v.data.ref)};
    return {v.type, v.data.ref};
}
// A single packed value is itself JSON. MSVC can select the JSON move
// constructor for {pack(v)}, flattening the argument list from [[tag,id]]
// to [tag,id]. Always preserve the outer array in the wire protocol.
static json one_arg(V v) { return json::array({pack(v)}); }
static void send(json const& msg) {
    auto line = msg.dump(-1, ' ', false, json::error_handler_t::replace);
    std::lock_guard<std::mutex> lock(channel_mutex);
    if (fprintf(channel, "%s\n", line.c_str()) < 0 || fflush(channel)) _exit(1);
}
static void enqueue(std::function<void()> job) {
    std::lock_guard<std::mutex> lock(jobs_mutex);
    bool wake = jobs.empty();
    jobs.push_back(std::move(job));
    if (wake) send({"wake"});
}
template<class F>
static auto on_main(F f) {
    auto job = std::make_shared<std::packaged_task<decltype(f())()>>(std::move(f));
    auto result = job->get_future();
    enqueue([job] { (*job)(); });
    return result.get();
}
static json receive() {
    std::string line;
    if (!std::getline(std::cin, line)) _exit(0);
    return json::parse(line);
}
static std::string last_error_safe(char const *msg) {
    return msg ? msg : "";
}
template<class F>
static bool guard_bool(F&& f) noexcept {
    try {
        return f();
    } catch (std::exception const& e) {
        try { last_error = e.what(); } catch (...) {}
        return false;
    } catch (...) {
        try { last_error = "unexpected C++ exception"; } catch (...) {}
        return false;
    }
}
template<class T, class F>
static T guard_value(T fallback, F&& f) noexcept {
    try {
        return f();
    } catch (std::exception const& e) {
        try { last_error = e.what(); } catch (...) {}
        return fallback;
    } catch (...) {
        try { last_error = "unexpected C++ exception"; } catch (...) {}
        return fallback;
    }
}
template<class F>
static void guard_void(F&& f) noexcept {
    try {
        f();
    } catch (std::exception const& e) {
        try { last_error = e.what(); } catch (...) {}
    } catch (...) {
        try { last_error = "unexpected C++ exception"; } catch (...) {}
    }
}
static void invoke(json const& request) {
    if (request.at(0) == "capabilities") {
        send({"capabilities", 1});
        return;
    }
    if (request.at(0) == "poll") {
        std::deque<std::function<void()>> ready;
        {
            std::lock_guard<std::mutex> lock(jobs_mutex);
            ready.swap(jobs);
        }
        for (auto& job : ready) job();
        send({"idle"});
        return;
    }
    std::string name = request.at(1);
    using Fn = V (*)(u4c,V*);
#ifdef _WIN32
    // Reject BYOND's @-prefixed stdcall exports rather than invoking them via __cdecl.
    if (!name.empty() && name[0] == '@') {
        send({"error", "stdcall (@-prefixed) exports are not supported by this worker: " + name});
        return;
    }
    auto fn = GetProcAddress(library, name.c_str());
#else
    auto fn = dlsym(library, name.c_str());
#endif
    if (!fn) { send({"missing"}); return; }
    if (request.at(0) == "resolve") { send({"result",pack(V{})}); return; }
    if (request.at(0) == "classic") {
        auto strings = request.at(2).get<std::vector<std::string>>();
        std::vector<const char*> args;
        args.reserve(strings.size());
        for (auto const& text : strings) args.push_back(text.c_str());
        using Classic = const char* (*)(int, const char**);
        auto text = reinterpret_cast<Classic>(fn)(args.size(), args.data());
        send({"result", {6, text ? text : ""}});
        return;
    }
    std::vector<V> args;
    for (auto const& a : request.at(2)) args.push_back(unpack(a));
    ResultRefs temporary(false);
    if (request.at(0) == "await") {
        using Await = void (*)(u4c, V*, V);
        reinterpret_cast<Await>(fn)(args.size(), args.data(), unpack(request.at(3)));
        send({"result", pack(V{})});
    } else {
        send({"result",pack(reinterpret_cast<Fn>(fn)(args.size(),args.data()))});
    }
}
#ifdef _WIN32
static std::wstring normalize_windows_library_path(wchar_t const *raw) {
    std::wstring path(raw);
    if (path.rfind(L"\\\\?\\", 0) != 0) return path;
    std::wstring rest = path.substr(4);
    if (rest.size() >= 4 &&
        (rest[0] == L'U' || rest[0] == L'u') &&
        (rest[1] == L'N' || rest[1] == L'n') &&
        (rest[2] == L'C' || rest[2] == L'c') &&
        rest[3] == L'\\') {
        std::wstring tail = rest.substr(4);
        if (!tail.empty() && 2 + tail.size() < MAX_PATH) return L"\\\\" + tail;
        return path;
    }
    if (rest.size() >= 3 &&
        ((rest[0] >= L'A' && rest[0] <= L'Z') || (rest[0] >= L'a' && rest[0] <= L'z')) &&
        rest[1] == L':' && rest[2] == L'\\' &&
        rest.size() < MAX_PATH) {
        return rest;
    }
    return path;
}
extern "C" __declspec(dllexport) int dmrun_extension_host(wchar_t const *path) {
    try {
        if (!path) return 1;
        main_thread = std::this_thread::get_id();
        // Reserve stdout for the protocol. DLL output must not corrupt the JSON stream.
        int out_fd = _fileno(stdout);
        if (out_fd < 0) return 1;
        int channel_fd = _dup(out_fd);
        if (channel_fd < 0) return 1;
        channel = _fdopen(channel_fd, "wb");
        if (!channel) {
            _close(channel_fd);
            return 1;
        }
        int err_fd = _fileno(stderr);
        if (err_fd >= 0) {
            if (_dup2(err_fd, out_fd) < 0) return 1;
            SetStdHandle(STD_OUTPUT_HANDLE, GetStdHandle(STD_ERROR_HANDLE));
        } else {
            FILE *nul = nullptr;
            if (freopen_s(&nul, "NUL", "w", stdout) != 0 || !nul) return 1;
            HANDLE nul_handle = CreateFileW(
                L"NUL",
                GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                nullptr,
                OPEN_EXISTING,
                0,
                nullptr);
            if (nul_handle == INVALID_HANDLE_VALUE) return 1;
            if (!SetStdHandle(STD_OUTPUT_HANDLE, nul_handle)) {
                CloseHandle(nul_handle);
                return 1;
            }
        }
        int in_fd = _fileno(stdin);
        if (in_fd < 0 || _setmode(in_fd, _O_BINARY) < 0) return 1;
        std::wstring load_path = normalize_windows_library_path(path);
        library = LoadLibraryExW(load_path.c_str(), nullptr, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR |
            LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (!library) {
            send({"fatal", "LoadLibraryExW failed with Windows error " + std::to_string(GetLastError())});
            return 1;
        }
        for (;;) invoke(receive());
    } catch (std::exception const& e) {
        if (channel) {
            try { send({"fatal", e.what()}); } catch (...) {}
        }
        return 1;
    } catch (...) {
        if (channel) {
            try { send({"fatal", "unexpected C++ exception"}); } catch (...) {}
        }
        return 1;
    }
}
#else
extern "C" int dmrun_extension_host(char const *path) {
    try {
        if (!path) return 1;
        main_thread = std::this_thread::get_id();
        int channel_fd = dup(STDOUT_FILENO);
        if (channel_fd < 0) return 1;
        channel = fdopen(channel_fd, "w");
        if (!channel) {
            close(channel_fd);
            return 1;
        }
        if (dup2(STDERR_FILENO, STDOUT_FILENO) < 0) return 1;
        library = dlopen(path, RTLD_NOW | RTLD_LOCAL);
        if (!library) { send({"fatal", dlerror()}); return 1; }
        for (;;) invoke(receive());
    } catch (std::exception const& e) {
        if (channel) {
            try { send({"fatal", e.what()}); } catch (...) {}
        }
        return 1;
    } catch (...) {
        if (channel) {
            try { send({"fatal", "unexpected C++ exception"}); } catch (...) {}
        }
        return 1;
    }
}
#endif
static bool request_main(char const *op, json args, json& result, bool persistent) {
    send({"callback", op, std::move(args), persistent});
    for (;;) {
        auto msg = receive();
        if (msg.at(0) == "return") { result = std::move(msg.at(1)); return true; }
        if (msg.at(0) == "error") { last_error = msg.at(1); return false; }
        invoke(msg);
    }
}
static bool request(char const *op, json args, json& result) {
    if (std::this_thread::get_id() == main_thread)
        return request_main(op, std::move(args), result, persistent_results);
    std::string error;
    bool ok = on_main([&] {
        if (request_main(op, std::move(args), result, true)) return true;
        error = last_error;
        return false;
    });
    if (!ok) last_error = std::move(error);
    return ok;
}
static bool value(char const *op, json args, V *out) {
    json r;
    if (!request(op, std::move(args), r)) return false;
    *out = unpack(r);
    return true;
}
static bool copied(std::string const& s, char *buf, u4c *size) {
    u4c need = s.size()+1, available = *size;
    *size = need;
    if (!buf || available < need) return false;
    memcpy(buf,s.c_str(),need);
    return true;
}
void Byond_GetVersion(u4c *v,u4c *b) { *v=516; *b=1694; }
bool Byond_LastError(char *buf,u4c *n) { return copied(last_error,buf,n); }
void Byond_SetLastError(char const *msg) { guard_void([&] { last_error = last_error_safe(msg); }); }
void ByondValue_Clear(V *v) { *v = {}; }
ByondValueType ByondValue_Type(V const *v) { return v->type; }
bool ByondValue_IsNull(V const *v) { return v->type == 0; }
bool ByondValue_IsNum(V const *v) { return v->type == 42; }
bool ByondValue_IsStr(V const *v) { return v->type == 6; }
bool ByondValue_IsList(V const *v) { return v->type == 15; }
bool ByondValue_IsTrue(V const *v) {
    return guard_bool([&] {
        if (!v->type) return false;
        if (v->type == 42) return v->data.num != 0;
        if (v->type == 6) return !string_at(v->data.ref).empty();
        return true;
    });
}
float ByondValue_GetNum(V const *v) { return v->type == 42 ? v->data.num : 0; }
u4c ByondValue_GetRef(V const *v) { return v->data.ref; }
void ByondValue_SetNum(V *v,float n) { *v={}; v->type=42; v->data.num=n; }
void ByondValue_SetRef(V *v,ByondValueType t,u4c id) { *v={}; v->type=t; v->data.ref=id; }
void ByondValue_SetStrId(V *v,u4c id) { ByondValue_SetRef(v,6,id); }
void ByondValue_SetStr(V *v,char const *s) {
    guard_void([&] {
        if (!s) { *v = {}; return; }
        ByondValue_SetStrId(v, intern(s));
    });
}
u4c Byond_AddGetStrId(char const *s) {
    return guard_value(u4c(-1), [&] { return s ? intern(s) : u4c(-1); });
}
u4c Byond_GetStrId(char const *s) {
    return guard_value(u4c(-1), [&] {
        if (!s) return u4c(-1);
        {
            std::lock_guard<std::mutex> lock(strings_mutex);
            auto i=strings.find(s);
            if (i != strings.end()) return i->second;
        }
        json r;
        return request("known_string",{s},r) && r.get<bool>() ? intern(s) : u4c(-1);
    });
}
bool ByondValue_Equals(V const *a,V const *b) {
    return a->type == b->type && (a->type == 42 ? a->data.num == b->data.num : a->data.ref == b->data.ref);
}
bool Byond_ToString(V const *v,char *buf,u4c *n) {
    return guard_bool([&] {
        if (v->type == 6) return copied(string_at(v->data.ref),buf,n);
        json r;
        return request("string",one_arg(*v),r) && copied(r.get<std::string>(),buf,n);
    });
}
bool Byond_ReadVar(V const *v,char const *name,V *out) {
    return guard_bool([&] { return value("get",{pack(*v),name},out); });
}
bool Byond_ReadVarByStrId(V const *v,u4c name,V *out) {
    return guard_bool([&] {
        std::string text;
        return lookup_string(name,text) && value("get",{pack(*v),text},out);
    });
}
bool Byond_WriteVar(V const *v,char const *name,V const *val) {
    return guard_bool([&] { json r; return request("set",{pack(*v),name,pack(*val)},r); });
}
bool Byond_WriteVarByStrId(V const *v,u4c name,V const *val) {
    return guard_bool([&] {
        std::string text;
        if (!lookup_string(name,text)) return false;
        json r;
        return request("set",{pack(*v),text,pack(*val)},r);
    });
}
bool Byond_CreateListLen(V *out,u4c n) {
    return guard_bool([&] { return value("list",{n},out); });
}
bool Byond_CreateList(V *out) { return Byond_CreateListLen(out,0); }
// A map update can contain tens of thousands of numbers. Decode directly into
// the caller's BYONDAPI buffer, preserving every IEEE-754 bit of each number.
static bool number_list(std::string const& packed,V *items,u4c count) {
    unsigned buffer=0, bits=0, bytes=0;
    static const std::string alphabet="ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    static const auto table=[] {
        std::array<int,256> lookup;
        lookup.fill(-1);
        for(size_t i=0;i<alphabet.size();++i) lookup[static_cast<unsigned char>(alphabet[i])]=i;
        return lookup;
    }();
    for (const unsigned char c:packed) {
        if(c=='=') break;
        int v=table[c];
        if(v<0) return false;
        buffer=(buffer<<6)|static_cast<unsigned>(v); bits+=6;
        if(bits>=8) {
            bits-=8;
            if(bytes/4>=count) return false;
            auto &item=items[bytes/4];
            if(!(bytes%4)) ByondValue_SetRef(&item,42,0);
            item.data.ref |= ((buffer>>bits)&255UL) << ((bytes%4)*8);
            ++bytes;
        }
    }
    return bytes==4ULL*count;
}
static bool read_list(V const *v,V *items,u4c *n,bool assoc) {
    return guard_bool([&] {
        json r;
        if (!items) {
            if (!request("item_count",{pack(*v),assoc},r)) { *n=0; return false; }
            *n=r.get<u4c>();
            return *n == 0;
        }
        if (!request("items",{pack(*v),assoc,true,*n},r)) { *n=0; return false; }
        if (r.is_object()) {
            u4c cap=*n; *n=r.at("count").get<u4c>();
            return cap>=*n && number_list(r.at("f32le").get_ref<const std::string&>(),items,*n);
        }
        u4c cap=*n; *n=r.size();
        if (*n && (!items || cap < *n)) return false;
        for (size_t i=0; i<*n; ++i) items[i]=unpack(r[i]);
        return true;
    });
}
bool Byond_ReadList(V const *v,V *items,u4c *n) { return read_list(v,items,n,false); }
bool Byond_ReadListAssoc(V const *v,V *items,u4c *n) { return read_list(v,items,n,true); }
static json values(V const *args,u4c n) {
    json out=json::array();
    for(u4c i=0;i<n;++i) out.push_back(pack(args[i]));
    return out;
}
bool Byond_WriteList(V const *v,V const *args,u4c n) {
    return guard_bool([&] { json r; return request("replace",{pack(*v),values(args,n)},r); });
}
bool Byond_ReadListIndex(V const *v,V const *idx,V *out) {
    return guard_bool([&] { return value("index",{pack(*v),pack(*idx)},out); });
}
bool Byond_WriteListIndex(V const *v,V const *idx,V const *item) {
    return guard_bool([&] { json r; return request("store",{pack(*v),pack(*idx),pack(*item)},r); });
}
bool Byond_CallProc(V const *v,char const *name,V const *args,u4c n,V *out) {
    return guard_bool([&] { return value("call",{pack(*v),name,values(args,n)},out); });
}
bool Byond_CallProcByStrId(V const *v,u4c name,V const *args,u4c n,V *out) {
    return guard_bool([&] {
        std::string text;
        return lookup_string(name,text) && value("call",{pack(*v),text,values(args,n)},out);
    });
}
bool Byond_CallGlobalProc(char const *name,V const *args,u4c n,V *out) {
    return guard_bool([&] { return value("global",{name,values(args,n)},out); });
}
bool Byond_CallGlobalProcByStrId(u4c name,V const *args,u4c n,V *out) {
    return guard_bool([&] {
        std::string text;
        return lookup_string(name,text) && value("global",{text,values(args,n)},out);
    });
}
bool Byond_Length(V const *v,V *out) {
    return guard_bool([&] { return value("length",one_arg(*v),out); });
}
bool Byond_LocateXYZ(CByondXYZ const *pos,V *out) {
    return guard_bool([&] { return value("locate",{pos->x,pos->y,pos->z},out); });
}
bool Byond_XYZ(V const *v,CByondXYZ *pos) {
    return guard_bool([&] {
        json r;
        if (!request("xyz",one_arg(*v),r)) return false;
        *pos={r.at(0).get<s2c>(),r.at(1).get<s2c>(),r.at(2).get<s2c>(),0};
        return true;
    });
}
bool Byond_New(V const *type,V const *args,u4c n,V *out) {
    return guard_bool([&] { return value("new",{pack(*type),values(args,n)},out); });
}
bool Byond_TestRef(V *v) {
    return guard_bool([&] {
        json r; if (!request("valid",one_arg(*v),r) || !r.get<bool>()) { *v={}; return false; }
        return true;
    });
}
static bool managed(V const *v) { return v->type && v->type != 6 && v->type != 42 && v->type != 14; }
void ByondValue_IncRef(V const *v) {
    guard_void([&] { if (!managed(v)) return; json r; request("retain",one_arg(*v),r); });
}
void ByondValue_DecRef(V const *v) {
    guard_void([&] { if (!managed(v)) return; json r; request("release",one_arg(*v),r); });
}
void Byond_CRASH(char const *msg) {
    try { send({"fatal", last_error_safe(msg)}); } catch (...) {}
    _exit(2);
}
u4c Byond_GetDMBVersion() { return 516; }
bool ByondValue_Equiv(V const *a,V const *b) {
    return guard_bool([&] {
        json r; return request("equiv",{pack(*a),pack(*b)},r) && r.get<bool>();
    });
}
bool ByondValue_IsType(V const *a,char const *type) {
    return guard_bool([&] {
        json r; return request("istype",{pack(*a),type},r) && r.get<bool>();
    });
}
bool Byond_ReadPointer(V const *p,V *out) {
    return guard_bool([&] { return value("deref",one_arg(*p),out); });
}
bool Byond_WritePointer(V const *p,V const *v) {
    return guard_bool([&] { json r; return request("set_pointer",{pack(*p),pack(*v)},r); });
}
bool Byond_Refcount(V const *v,u4c *n) {
    return guard_bool([&] {
        json r; if (!request("refcount",one_arg(*v),r)) return false;
        *n=r.get<u4c>(); return true;
    });
}
u4c Byond_ListRemove(V const *v,V const *args,u4c n) {
    return guard_value(u4c(0), [&] {
        json r; return request("remove",{pack(*v),values(args,n)},r) ? r.get<u4c>() : u4c(0);
    });
}
bool Byond_LocateIn(V const *type,V const *list,V *out) {
    return guard_bool([&] {
        if (!type || !out) {
            last_error = !type ? "null type pointer" : "null result pointer";
            return false;
        }
        // A null container pointer means locate(type) in the world, distinct
        // from a pointer to a DM null value.
        return value("locate_in",{pack(*type),list ? pack(*list) : json(nullptr)},out);
    });
}
bool Byond_NewArglist(V const *type,V const *args,V *out) {
    return guard_bool([&] { return value("new_arglist",{pack(*type),pack(*args)},out); });
}
bool Byond_CreateDimensionalList(V *out,u4c const *sizes,u4c n) {
    return guard_bool([&] {
        if (!out) {
            last_error = "null result pointer";
            return false;
        }
        if (!n) return Byond_CreateList(out);
        if (!sizes) {
            last_error = "null dimension array";
            return false;
        }
        if (n > 255) {
            last_error = "too many BYONDAPI list dimensions";
            return false;
        }
        return value("dimlist",json::array({std::vector<u4c>(sizes,sizes+n)}),out);
    });
}
static bool pixloc(char const *op, json args, CByondPixLoc *out) {
    return guard_bool([&] {
        json r;
        if (!request(op, std::move(args), r)) return false;
        u4c x = r.at(0).get<u4c>(), y = r.at(1).get<u4c>();
        memcpy(&out->x, &x, sizeof(x));
        memcpy(&out->y, &y, sizeof(y));
        out->z = r.at(2).get<s2c>();
        return true;
    });
}
bool Byond_PixLoc(V const *src, CByondPixLoc *out) {
    return guard_bool([&] { return pixloc("pixloc", one_arg(*src), out); });
}
bool Byond_BoundPixLoc(V const *src, u1c dir, CByondPixLoc *out) {
    return guard_bool([&] { return pixloc("bound_pixloc", {pack(*src), dir}, out); });
}
bool Byond_Block(CByondXYZ const *a, CByondXYZ const *b, V *items, u4c *n) {
    return guard_bool([&] {
        json r;
        if (!request("block", {a->x,a->y,a->z,b->x,b->y,b->z,items ? *n : 0}, r)) {
            *n = 0;
            return false;
        }
        *n = r.at("count").get<u4c>();
        if (!r.contains("items")) return *n == 0;
        for (u4c i = 0; i < *n; ++i) items[i] = unpack(r["items"][i]);
        return true;
    });
}
bool Byond_Return(V const *waiting, V const *result) {
    return guard_bool([&] {
        json r;
        return request("complete", {pack(*waiting),pack(*result)}, r) && r.get<bool>();
    });
}
V Byond_ThreadSync(ByondCallback callback, void *data, bool block) {
    return guard_value(V{}, [&] {
        auto run = [=] {
            ResultRefs persistent(true);
            return callback(data);
        };
        if (std::this_thread::get_id() == main_thread) return run();
        if (block) return on_main(run);
        enqueue([run] { run(); });
        return V{};
    });
}
