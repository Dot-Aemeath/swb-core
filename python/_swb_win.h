/* Win32 implementations of the few POSIX calls used by _swb_fast.c. */
#pragma once
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <process.h>
#include <stdlib.h>

typedef HANDLE pthread_t;
typedef SRWLOCK pthread_mutex_t;
typedef CONDITION_VARIABLE pthread_cond_t;
typedef struct { size_t stack; } pthread_attr_t;

#define pthread_mutex_init(m, a) InitializeSRWLock(m)
#define pthread_mutex_destroy(m) ((void)(m))
#define pthread_mutex_lock(m) AcquireSRWLockExclusive(m)
#define pthread_mutex_unlock(m) ReleaseSRWLockExclusive(m)
#define pthread_cond_init(c, a) InitializeConditionVariable(c)
#define pthread_cond_destroy(c) ((void)(c))
#define pthread_cond_wait(c, m) SleepConditionVariableSRW(c, m, INFINITE, 0)
#define pthread_cond_signal(c) WakeConditionVariable(c)
#define pthread_cond_broadcast(c) WakeAllConditionVariable(c)
#define pthread_attr_init(a) ((a)->stack = 0)
#define pthread_attr_setstacksize(a, n) ((a)->stack = (n))
#define pthread_attr_destroy(a) ((void)(a))

typedef struct { void *(*run)(void *); void *arg; } SwbThreadStart;

static unsigned __stdcall swb_thread_main(void *raw) {
    SwbThreadStart start = *(SwbThreadStart *)raw;
    free(raw);
    start.run(start.arg);
    return 0;
}

static int pthread_create(pthread_t *out, const pthread_attr_t *attr, void *(*run)(void *), void *arg) {
    SwbThreadStart *start = (SwbThreadStart *)malloc(sizeof(*start));
    if (!start) {
        return 1;
    }
    start->run = run;
    start->arg = arg;
    /* Without the flag the size only sets the initial commit, not the reserve. */
    uintptr_t h = _beginthreadex(NULL, (unsigned)attr->stack, swb_thread_main, start,
                                 STACK_SIZE_PARAM_IS_A_RESERVATION, NULL);
    if (!h) {
        free(start);
        return 1;
    }
    *out = (HANDLE)h;
    return 0;
}

static void pthread_join(pthread_t t, void **result) {
    (void)result;
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
}

static void *dlsym(void *handle, const char *name) {
    return (void *)GetProcAddress((HMODULE)handle, name);
}
