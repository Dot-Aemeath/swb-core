/* Entry point of the single-file `swb_core` extension.
 *
 * It only unpacks the embedded Python sources and data (see loader.py), so
 * the few stable-ABI declarations below replace a Python.h dependency. */
#include <stddef.h>
#if defined(_WIN32)
#define SWB_API __declspec(dllexport)
#define PY_API __declspec(dllimport)
#else
#define SWB_API __attribute__((visibility("default")))
#define PY_API extern
#endif

typedef struct _object PyObject;
typedef struct {
    ptrdiff_t refs;
    void *type;
    PyObject *(*init)(void);
    ptrdiff_t index;
    PyObject *copy;
} ModuleBase;
typedef struct {
    int slot;
    void *value;
} ModuleSlot;
typedef struct {
    ModuleBase base;
    const char *name, *doc;
    ptrdiff_t size;
    void *methods;
    ModuleSlot *slots;
    void *traverse, *clear, *free;
} ModuleDef;

PY_API PyObject *PyModuleDef_Init(ModuleDef *);
PY_API PyObject *PyModule_GetDict(PyObject *);
PY_API PyObject *PyBytes_FromStringAndSize(const char *, ptrdiff_t);
PY_API PyObject *PyEval_GetBuiltins(void);
PY_API PyObject *Py_CompileString(const char *, const char *, int);
PY_API PyObject *PyEval_EvalCode(PyObject *, PyObject *, PyObject *);
PY_API int PyDict_SetItemString(PyObject *, const char *, PyObject *);
PY_API void Py_DecRef(PyObject *);

extern const char swb_loader[];
extern const unsigned char swb_payload[];
extern const size_t swb_payload_size;

static int run(PyObject *module) {
    PyObject *scope = PyModule_GetDict(module);
    PyObject *raw = PyBytes_FromStringAndSize((const char *)swb_payload, (ptrdiff_t)swb_payload_size);
    PyObject *code = NULL, *done = NULL;
    if (raw && !PyDict_SetItemString(scope, "_payload", raw) &&
        !PyDict_SetItemString(scope, "__builtins__", PyEval_GetBuiltins())) {
        code = Py_CompileString(swb_loader, "swb_core/loader.py", 257);
    }
    if (code) {
        done = PyEval_EvalCode(code, scope, scope);
    }
    Py_DecRef(raw);
    Py_DecRef(code);
    Py_DecRef(done);
    return done ? 0 : -1;
}

static ModuleSlot slots[] = {{2, (void *)run}, {0, NULL}};
static ModuleDef definition = {.base = {.refs = 1}, .name = "swb_core", .slots = slots};

SWB_API PyObject *PyInit_swb_core(void) { return PyModuleDef_Init(&definition); }
