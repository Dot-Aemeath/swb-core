/*
 * _swb_fast.c — Zero-dependency C pthread work-stealing dispatcher for libswb.so.
 *
 * No Python.h dependency: loaded via ctypes.CDLL (which automatically releases
 * the GIL across every call) and dynamically resolves swb_batch_rl and Blood
 * thread-lifecycle hooks from any libswb.so handle (base 982, winter 1064, or
 * /tmp probe builds).
 *
 * Build example:
 *   $BLOOD_CC -O3 -shared -fPIC -pthread python/_swb_fast.c -ldl -o /tmp/libswb_fast.so
 */
#define _GNU_SOURCE
#ifdef _WIN32
#include "_swb_win.h"
#define SWB_API __declspec(dllexport)
#else
#include <dlfcn.h>
#include <pthread.h>
#define SWB_API
#endif
#include <stdatomic.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(__x86_64__) || defined(__i386__)
#include <immintrin.h>
#define SWB_PAUSE() _mm_pause()
#else
#define SWB_PAUSE() ((void)0)
#endif

typedef uint32_t (*swb_batch_rl_fn)(
    void *ls_ptr, size_t ls_len, uint64_t stride,
    const int64_t *actions_ptr, size_t actions_len,
    uint8_t *obs_ptr, size_t obs_len,
    uint8_t *oracle_ptr, size_t oracle_len,
    uint8_t *mask_ptr, size_t mask_len,
    float *reward_ptr, size_t reward_len,
    uint8_t *done_ptr, size_t done_len,
    uint8_t *seats_ptr, size_t seats_len,
    uint64_t anti,
    const uint8_t *unknown_ptr, size_t unknown_len
);

typedef int32_t (*blood_thread_enter_fn)(void);
typedef void (*blood_thread_leave_fn)(void);
typedef int32_t (*blood_last_trap_code_fn)(void);
typedef const char *(*blood_last_trap_msg_fn)(void);

typedef struct SwbJob {
    uint8_t *state_base;
    size_t n;
    uint64_t stride;
    size_t obs_width;
    size_t oracle_width;
    const int64_t *actions;
    uint8_t *obs;
    uint8_t *oracle;
    uint8_t *mask;
    float *reward;
    uint8_t *done;
    uint8_t *seats;
    uint64_t anti_loop;
    const uint8_t *overlay;
    size_t overlay_len;
    bool has_step;
    size_t chunk_size;
} SwbJob;

typedef struct SwbFastPool {
    swb_batch_rl_fn batch_rl;
    blood_thread_enter_fn thread_enter;
    blood_thread_leave_fn thread_leave;
    blood_last_trap_code_fn trap_code;
    blood_last_trap_msg_fn trap_msg;

    size_t lane_bytes;
    size_t n_threads;   /* Total participating threads (>= 1) */
    size_t n_workers;   /* Background pthreads (= n_threads - 1) */
    pthread_t *threads;

    pthread_mutex_t mu;
    pthread_cond_t wake_cv;
    pthread_cond_t done_cv;

    _Atomic uint64_t generation;
    _Atomic size_t next_idx;
    _Atomic size_t active_done;
    _Atomic size_t sleeping;
    _Atomic int shutdown;
    _Atomic int err_kind;   /* 0=ok, 1=rejected, 2=trap */

    size_t target_workers;  /* Background workers active in current job */
    SwbJob job;

    pthread_mutex_t err_mu;
    char err_msg[512];
} SwbFastPool;

static void record_error(SwbFastPool *pool, int kind, const char *msg) {
    int expected = 0;
    if (atomic_compare_exchange_strong_explicit(
            &pool->err_kind, &expected, kind,
            memory_order_acq_rel, memory_order_acquire)) {
        pthread_mutex_lock(&pool->err_mu);
        if (msg && msg[0]) {
            snprintf(pool->err_msg, sizeof(pool->err_msg), "%s", msg);
        } else if (kind == 2) {
            snprintf(pool->err_msg, sizeof(pool->err_msg), "Blood runtime trap");
        } else {
            snprintf(pool->err_msg, sizeof(pool->err_msg), "swb_batch_rl rejected its input");
        }
        pthread_mutex_unlock(&pool->err_mu);
    }
    /* Stop further chunk claiming immediately. */
    atomic_store_explicit(&pool->next_idx, pool->job.n, memory_order_release);
}

static void run_chunks(SwbFastPool *pool) {
    const SwbJob *j = &pool->job;
    const size_t n = j->n;
    const size_t chunk = j->chunk_size;
    const size_t lane_bytes = pool->lane_bytes;
    const size_t ow = j->obs_width;
    const size_t rw = j->oracle_width;
    const bool step = j->has_step;

    static const int64_t empty_i64 = 0;
    static const float empty_f32 = 0.0f;
    static const uint8_t empty_u8 = 0;

    for (;;) {
        size_t lo = atomic_fetch_add_explicit(&pool->next_idx, chunk, memory_order_relaxed);
        if (lo >= n) {
            break;
        }
        size_t hi = lo + chunk;
        if (hi > n) {
            hi = n;
        }
        size_t cnt = hi - lo;
        size_t mc = step ? cnt : 0;

        uint32_t st = pool->batch_rl(
            j->state_base + lo * lane_bytes, cnt, j->stride,
            step ? (j->actions + lo) : &empty_i64, mc,
            j->obs + lo * ow, cnt * ow,
            rw ? (j->oracle + lo * rw) : (uint8_t *)&empty_u8, cnt * rw,
            j->mask + lo * 112, cnt * 112,
            step ? (j->reward + lo) : (float *)&empty_f32, mc,
            step ? (j->done + lo) : (uint8_t *)&empty_u8, mc,
            j->seats + lo, cnt,
            j->anti_loop,
            j->overlay_len ? j->overlay : &empty_u8, j->overlay_len
        );

        int32_t trap = pool->trap_code ? pool->trap_code() : 0;
        if (trap != 0) {
            const char *msg = pool->trap_msg ? pool->trap_msg() : NULL;
            record_error(pool, 2, msg);
            break;
        }
        if (st != 1) {
            record_error(pool, 1, "swb_batch_rl rejected its input");
            break;
        }
    }
}

typedef struct WorkerArg {
    SwbFastPool *pool;
    size_t worker_id;
} WorkerArg;

static void *worker_main(void *raw) {
    WorkerArg *arg = (WorkerArg *)raw;
    SwbFastPool *pool = arg->pool;
    size_t wid = arg->worker_id;
    free(arg);

    if (pool->thread_enter) {
        pool->thread_enter();
    }

    uint64_t seen_gen = 0;
    for (;;) {
        uint64_t gen = atomic_load_explicit(&pool->generation, memory_order_acquire);
        if (gen == seen_gen) {
            /* Short adaptive spin for low-latency back-to-back steps. */
            int spins = 0;
            while (gen == seen_gen && spins < 2000) {
                if (atomic_load_explicit(&pool->shutdown, memory_order_acquire)) {
                    break;
                }
                SWB_PAUSE();
                gen = atomic_load_explicit(&pool->generation, memory_order_acquire);
                spins++;
            }
        }
        if (gen == seen_gen) {
            pthread_mutex_lock(&pool->mu);
            atomic_fetch_add_explicit(&pool->sleeping, 1, memory_order_seq_cst);
            while ((gen = atomic_load_explicit(&pool->generation, memory_order_seq_cst)) == seen_gen &&
                   !atomic_load_explicit(&pool->shutdown, memory_order_seq_cst)) {
                pthread_cond_wait(&pool->wake_cv, &pool->mu);
            }
            atomic_fetch_sub_explicit(&pool->sleeping, 1, memory_order_seq_cst);
            pthread_mutex_unlock(&pool->mu);
        }
        if (atomic_load_explicit(&pool->shutdown, memory_order_acquire)) {
            break;
        }
        seen_gen = gen;
        if (wid < pool->target_workers) {
            run_chunks(pool);
        }
        /* All n_workers acknowledge every generation so target_workers/job are
           fully quiescent before swb_fast_batch_rl returns. */
        size_t done = atomic_fetch_add_explicit(&pool->active_done, 1, memory_order_acq_rel) + 1;
        if (done == pool->n_workers) {
            pthread_mutex_lock(&pool->mu);
            pthread_cond_signal(&pool->done_cv);
            pthread_mutex_unlock(&pool->mu);
        }
    }

    if (pool->thread_leave) {
        pool->thread_leave();
    }
    return NULL;
}

SWB_API void *swb_fast_pool_create(void *dl_handle, size_t lane_bytes, size_t n_threads) {
    if (!dl_handle || lane_bytes == 0) {
        return NULL;
    }
    swb_batch_rl_fn batch_rl = (swb_batch_rl_fn)dlsym(dl_handle, "swb_batch_rl");
    if (!batch_rl) {
        return NULL;
    }

    SwbFastPool *pool = (SwbFastPool *)calloc(1, sizeof(SwbFastPool));
    if (!pool) {
        return NULL;
    }
    pool->batch_rl = batch_rl;
    pool->thread_enter = (blood_thread_enter_fn)dlsym(dl_handle, "blood_thread_enter");
    pool->thread_leave = (blood_thread_leave_fn)dlsym(dl_handle, "blood_thread_leave");
    pool->trap_code = (blood_last_trap_code_fn)dlsym(dl_handle, "blood_last_trap_code");
    pool->trap_msg = (blood_last_trap_msg_fn)dlsym(dl_handle, "blood_last_trap_msg");
    pool->lane_bytes = lane_bytes;
    pool->n_threads = n_threads < 1 ? 1 : n_threads;
    pool->n_workers = pool->n_threads - 1;

    pthread_mutex_init(&pool->mu, NULL);
    pthread_mutex_init(&pool->err_mu, NULL);
    pthread_cond_init(&pool->wake_cv, NULL);
    pthread_cond_init(&pool->done_cv, NULL);
    atomic_init(&pool->generation, 0);
    atomic_init(&pool->next_idx, 0);
    atomic_init(&pool->active_done, 0);
    atomic_init(&pool->sleeping, 0);
    atomic_init(&pool->shutdown, 0);
    atomic_init(&pool->err_kind, 0);

    if (pool->n_workers > 0) {
        pool->threads = (pthread_t *)calloc(pool->n_workers, sizeof(pthread_t));
        if (!pool->threads) {
            pthread_cond_destroy(&pool->done_cv);
            pthread_cond_destroy(&pool->wake_cv);
            pthread_mutex_destroy(&pool->err_mu);
            pthread_mutex_destroy(&pool->mu);
            free(pool);
            return NULL;
        }
        pthread_attr_t attr;
        pthread_attr_init(&attr);
        /* Generous 4 MiB stack per worker for Blood's batch_rows stack frames. */
        pthread_attr_setstacksize(&attr, 4u * 1024u * 1024u);

        size_t created = 0;
        for (size_t i = 0; i < pool->n_workers; i++) {
            WorkerArg *arg = (WorkerArg *)malloc(sizeof(WorkerArg));
            if (!arg) {
                break;
            }
            arg->pool = pool;
            arg->worker_id = i;
            if (pthread_create(&pool->threads[i], &attr, worker_main, arg) != 0) {
                free(arg);
                break;
            }
            created++;
        }
        pthread_attr_destroy(&attr);
        if (created != pool->n_workers) {
            pool->n_workers = created;
            pool->n_threads = created + 1;
        }
    }
    return pool;
}

SWB_API void swb_fast_pool_destroy(void *raw) {
    SwbFastPool *pool = (SwbFastPool *)raw;
    if (!pool) {
        return;
    }
    if (pool->n_workers > 0) {
        pthread_mutex_lock(&pool->mu);
        atomic_store_explicit(&pool->shutdown, 1, memory_order_release);
        pthread_cond_broadcast(&pool->wake_cv);
        pthread_mutex_unlock(&pool->mu);
        for (size_t i = 0; i < pool->n_workers; i++) {
            pthread_join(pool->threads[i], NULL);
        }
        free(pool->threads);
    }
    pthread_cond_destroy(&pool->done_cv);
    pthread_cond_destroy(&pool->wake_cv);
    pthread_mutex_destroy(&pool->err_mu);
    pthread_mutex_destroy(&pool->mu);
    free(pool);
}

SWB_API const char *swb_fast_pool_last_error(void *raw) {
    SwbFastPool *pool = (SwbFastPool *)raw;
    if (!pool) {
        return "";
    }
    return pool->err_msg;
}

/*
 * Returns:
 *   0 = success
 *   1 = swb_batch_rl rejected input (ValueError)
 *   2 = Blood runtime trap (RuntimeError)
 */
SWB_API int32_t swb_fast_batch_rl(
    void *raw,
    void *state_base,
    size_t n,
    uint64_t stride,
    size_t obs_width,
    size_t oracle_width,
    const int64_t *actions,
    size_t actions_len,
    uint8_t *obs,
    uint8_t *oracle,
    uint8_t *mask,
    float *reward,
    uint8_t *done,
    uint8_t *seats,
    uint64_t anti_loop,
    const uint8_t *overlay,
    size_t overlay_len
) {
    SwbFastPool *pool = (SwbFastPool *)raw;
    if (!pool || n == 0) {
        return 0;
    }

    /* Single-thread fast path: zero synchronization, zero chunking overhead. */
    if (pool->n_workers == 0 || n < 16) {
        static const int64_t empty_i64 = 0;
        static const float empty_f32 = 0.0f;
        static const uint8_t empty_u8 = 0;
        bool step = actions_len != 0;
        size_t mc = step ? n : 0;
        uint32_t st = pool->batch_rl(
            state_base, n, stride,
            step ? actions : &empty_i64, mc,
            obs, n * obs_width,
            oracle_width ? oracle : (uint8_t *)&empty_u8, n * oracle_width,
            mask, n * 112,
            step ? reward : (float *)&empty_f32, mc,
            step ? done : (uint8_t *)&empty_u8, mc,
            seats, n,
            anti_loop,
            overlay_len ? overlay : &empty_u8, overlay_len
        );
        int32_t trap = pool->trap_code ? pool->trap_code() : 0;
        if (trap != 0) {
            const char *msg = pool->trap_msg ? pool->trap_msg() : NULL;
            snprintf(pool->err_msg, sizeof(pool->err_msg), "%s", msg ? msg : "Blood runtime trap");
            return 2;
        }
        if (st != 1) {
            snprintf(pool->err_msg, sizeof(pool->err_msg), "swb_batch_rl rejected its input");
            return 1;
        }
        return 0;
    }

    /* Choose fine-grained work-stealing chunk size (4..32 lanes, ~4 chunks/thread). */
    size_t active_threads = pool->n_threads;
    if (active_threads > n / 4) {
        active_threads = n / 4;
        if (active_threads < 1) {
            active_threads = 1;
        }
    }
    size_t chunk = n / (active_threads * 4);
    if (chunk < 4) {
        chunk = 4;
    } else if (chunk > 32) {
        chunk = 32;
    }

    pool->job.state_base = (uint8_t *)state_base;
    pool->job.n = n;
    pool->job.stride = stride;
    pool->job.obs_width = obs_width;
    pool->job.oracle_width = oracle_width;
    pool->job.actions = actions;
    pool->job.obs = obs;
    pool->job.oracle = oracle;
    pool->job.mask = mask;
    pool->job.reward = reward;
    pool->job.done = done;
    pool->job.seats = seats;
    pool->job.anti_loop = anti_loop;
    pool->job.overlay = overlay;
    pool->job.overlay_len = overlay_len;
    pool->job.has_step = (actions_len != 0);
    pool->job.chunk_size = chunk;

    size_t bg = active_threads - 1;
    pool->target_workers = bg;
    atomic_store_explicit(&pool->next_idx, 0, memory_order_relaxed);
    atomic_store_explicit(&pool->active_done, 0, memory_order_relaxed);
    atomic_store_explicit(&pool->err_kind, 0, memory_order_relaxed);
    pool->err_msg[0] = '\0';

    /* Dekker seq_cst publish: increment generation BEFORE checking sleeping. */
    atomic_fetch_add_explicit(&pool->generation, 1, memory_order_seq_cst);
    if (atomic_load_explicit(&pool->sleeping, memory_order_seq_cst) > 0) {
        pthread_mutex_lock(&pool->mu);
        pthread_cond_broadcast(&pool->wake_cv);
        pthread_mutex_unlock(&pool->mu);
    }

    /* Main thread participates immediately as worker 0. */
    run_chunks(pool);

    const size_t total_workers = pool->n_workers;
    int spins = 0;
    while (atomic_load_explicit(&pool->active_done, memory_order_acquire) < total_workers && spins < 4000) {
        SWB_PAUSE();
        spins++;
    }
    if (atomic_load_explicit(&pool->active_done, memory_order_acquire) < total_workers) {
        pthread_mutex_lock(&pool->mu);
        while (atomic_load_explicit(&pool->active_done, memory_order_acquire) < total_workers) {
            pthread_cond_wait(&pool->done_cv, &pool->mu);
        }
        pthread_mutex_unlock(&pool->mu);
    }

    return atomic_load_explicit(&pool->err_kind, memory_order_acquire);
}
