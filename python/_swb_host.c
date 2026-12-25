/* Host services used by the native teacher: network evaluation and tanhf.
 * The callback belongs to the calling thread, so games searching at the same
 * time can use different evaluators. */
#include <math.h>
#include <stddef.h>
#include <stdint.h>

typedef int32_t (*swb_eval_fn)(const uint8_t *obs, const uint8_t *masks, uint64_t rows, float *values, float *logits);

static _Thread_local swb_eval_fn evaluator;

void swb_host_connect(uint64_t address) { evaluator = (swb_eval_fn)(uintptr_t)address; }

int32_t swb_host_predict(const uint8_t *obs, size_t obs_len, const uint8_t *masks, size_t mask_len, uint64_t rows,
                         float *values, size_t value_len, float *logits, size_t logit_len) {
    (void)obs_len;
    if (!evaluator || value_len != rows) {
        return 0;
    }
    return evaluator(obs, mask_len ? masks : NULL, rows, values, logit_len ? logits : NULL);
}

float swb_host_tanh(float x) { return tanhf(x); }
