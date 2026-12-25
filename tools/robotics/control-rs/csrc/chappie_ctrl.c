/* CHAPPIE joint-control MuJoCo shim.
 *
 * Loads libmujoco at runtime with dlopen/dlsym and exposes a small
 * struct-free C API to Rust. All MuJoCo struct knowledge stays here,
 * compiled against the real MuJoCo headers from the installed Python
 * package. Nothing here simulates physics: MuJoCo is the only authority.
 */
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <mujoco/mujoco.h>

typedef struct {
  mjModel* m;
  mjData* d;
} ChpCtrl;

typedef const char* (*fn_versionString)(void);
typedef mjModel* (*fn_loadXML)(const char*, const mjVFS*, char*, int);
typedef mjData* (*fn_makeData)(const mjModel*);
typedef void (*fn_deleteData)(mjData*);
typedef void (*fn_deleteModel)(mjModel*);
typedef void (*fn_resetData)(const mjModel*, mjData*);
typedef void (*fn_forward)(const mjModel*, mjData*);
typedef void (*fn_step)(mjModel*, mjData*);
typedef int (*fn_name2id)(const mjModel*, int, const char*);
typedef const char* (*fn_id2name)(const mjModel*, int, int);
typedef void (*fn_resetDataKeyframe)(const mjModel*, mjData*, int);
typedef void (*fn_subtreeVel)(const mjModel*, mjData*);
typedef void (*fn_contactForce)(const mjModel*, const mjData*, int, mjtNum*);

static void* g_lib = NULL;
static fn_versionString p_versionString = NULL;
static fn_loadXML p_loadXML = NULL;
static fn_makeData p_makeData = NULL;
static fn_deleteData p_deleteData = NULL;
static fn_deleteModel p_deleteModel = NULL;
static fn_resetData p_resetData = NULL;
static fn_forward p_forward = NULL;
static fn_step p_step = NULL;
static fn_name2id p_name2id = NULL;
static fn_id2name p_id2name = NULL;
static fn_resetDataKeyframe p_resetDataKeyframe = NULL;
static fn_subtreeVel p_subtreeVel = NULL;
static fn_contactForce p_contactForce = NULL;

static int load_library(char* err, int errcap) {
  if (g_lib != NULL) {
    return 1;
  }
  const char* path = getenv("CHAPPIE_MUJOCO_LIB");
  if (path == NULL || path[0] == '\0') {
    path = CHAPPIE_DEFAULT_MUJOCO_LIB;
  }
  g_lib = dlopen(path, RTLD_NOW | RTLD_LOCAL);
  if (g_lib == NULL) {
    snprintf(err, errcap, "dlopen(%s) failed: %s", path, dlerror());
    return 0;
  }
#define LOAD_SYM(name)                                                      \
  p_##name = (fn_##name)dlsym(g_lib, "mj_" #name);                          \
  if (p_##name == NULL) {                                                   \
    snprintf(err, errcap, "dlsym(mj_%s) failed in %s", #name, path);        \
    return 0;                                                               \
  }
  LOAD_SYM(versionString)
  LOAD_SYM(loadXML)
  LOAD_SYM(makeData)
  LOAD_SYM(deleteData)
  LOAD_SYM(deleteModel)
  LOAD_SYM(resetData)
  LOAD_SYM(forward)
  LOAD_SYM(step)
  LOAD_SYM(name2id)
  LOAD_SYM(id2name)
  LOAD_SYM(resetDataKeyframe)
  LOAD_SYM(subtreeVel)
  LOAD_SYM(contactForce)
#undef LOAD_SYM
  return 1;
}

ChpCtrl* chp_open(const char* xml_path, char* err, int errcap) {
  if (err != NULL && errcap > 0) {
    err[0] = '\0';
  }
  if (!load_library(err, errcap)) {
    return NULL;
  }
  mjModel* m = p_loadXML(xml_path, NULL, err, errcap);
  if (m == NULL) {
    return NULL;
  }
  mjData* d = p_makeData(m);
  if (d == NULL) {
    p_deleteModel(m);
    if (err != NULL && errcap > 0) {
      snprintf(err, errcap, "mj_makeData failed for %s", xml_path);
    }
    return NULL;
  }
  p_resetData(m, d);
  p_forward(m, d);
  ChpCtrl* c = (ChpCtrl*)calloc(1, sizeof(ChpCtrl));
  if (c == NULL) {
    p_deleteData(d);
    p_deleteModel(m);
    if (err != NULL && errcap > 0) {
      snprintf(err, errcap, "out of memory");
    }
    return NULL;
  }
  c->m = m;
  c->d = d;
  return c;
}

void chp_close(ChpCtrl* c) {
  if (c == NULL) {
    return;
  }
  if (c->d != NULL) {
    p_deleteData(c->d);
  }
  if (c->m != NULL) {
    p_deleteModel(c->m);
  }
  free(c);
}

const char* chp_version(void) {
  return (p_versionString != NULL) ? p_versionString() : "unknown";
}

void chp_dims(ChpCtrl* c, int* out) {
  out[0] = c->m->nq;
  out[1] = c->m->nv;
  out[2] = c->m->nu;
  out[3] = c->m->njnt;
  out[4] = c->m->nbody;
}

int chp_joint_id(ChpCtrl* c, const char* name) {
  return p_name2id(c->m, mjOBJ_JOINT, name);
}

const char* chp_joint_name(ChpCtrl* c, int j) {
  const char* name = p_id2name(c->m, mjOBJ_JOINT, j);
  return name != NULL ? name : "";
}

int chp_joint_info(ChpCtrl* c, int j, int* type, int* qposadr, int* dofadr,
                   int* limited, double* range2) {
  if (j < 0 || j >= c->m->njnt) {
    return 0;
  }
  type[0] = (int)c->m->jnt_type[j];
  qposadr[0] = (int)c->m->jnt_qposadr[j];
  dofadr[0] = (int)c->m->jnt_dofadr[j];
  limited[0] = (int)c->m->jnt_limited[j];
  range2[0] = (double)c->m->jnt_range[2*j+0];
  range2[1] = (double)c->m->jnt_range[2*j+1];
  return 1;
}

int chp_actuator_id(ChpCtrl* c, const char* name) {
  return p_name2id(c->m, mjOBJ_ACTUATOR, name);
}

const char* chp_actuator_name(ChpCtrl* c, int a) {
  const char* name = p_id2name(c->m, mjOBJ_ACTUATOR, a);
  return name != NULL ? name : "";
}

int chp_actuator_joint(ChpCtrl* c, int a) {
  if (a < 0 || a >= c->m->nu) {
    return -1;
  }
  return (int)c->m->actuator_trnid[2*a+0];
}

int chp_actuator_ctrlrange(ChpCtrl* c, int a, int* limited, double* lo, double* hi) {
  if (a < 0 || a >= c->m->nu) {
    return 0;
  }
  limited[0] = (int)c->m->actuator_ctrllimited[a];
  lo[0] = (double)c->m->actuator_ctrlrange[2*a+0];
  hi[0] = (double)c->m->actuator_ctrlrange[2*a+1];
  return 1;
}

void chp_get_qpos(ChpCtrl* c, double* dst) {
  memcpy(dst, c->d->qpos, sizeof(double) * (size_t)c->m->nq);
}

void chp_get_qvel(ChpCtrl* c, double* dst) {
  memcpy(dst, c->d->qvel, sizeof(double) * (size_t)c->m->nv);
}

void chp_get_ctrl(ChpCtrl* c, double* dst) {
  memcpy(dst, c->d->ctrl, sizeof(double) * (size_t)c->m->nu);
}

void chp_get_actuator_force(ChpCtrl* c, double* dst) {
  memcpy(dst, c->d->actuator_force, sizeof(double) * (size_t)c->m->nu);
}

void chp_set_ctrl(ChpCtrl* c, const double* src) {
  memcpy(c->d->ctrl, src, sizeof(double) * (size_t)c->m->nu);
}

void chp_set_qpos(ChpCtrl* c, const double* src) {
  memcpy(c->d->qpos, src, sizeof(double) * (size_t)c->m->nq);
}

void chp_set_qvel(ChpCtrl* c, const double* src) {
  memcpy(c->d->qvel, src, sizeof(double) * (size_t)c->m->nv);
}

void chp_reset(ChpCtrl* c) {
  p_resetData(c->m, c->d);
  p_forward(c->m, c->d);
}

void chp_forward(ChpCtrl* c) {
  p_forward(c->m, c->d);
}

void chp_step(ChpCtrl* c) {
  p_step(c->m, c->d);
}

double chp_time(ChpCtrl* c) {
  return (double)c->d->time;
}

void chp_set_gravity(ChpCtrl* c, double gx, double gy, double gz) {
  c->m->opt.gravity[0] = gx;
  c->m->opt.gravity[1] = gy;
  c->m->opt.gravity[2] = gz;
}

void chp_get_gravity(ChpCtrl* c, double* out) {
  out[0] = (double)c->m->opt.gravity[0];
  out[1] = (double)c->m->opt.gravity[1];
  out[2] = (double)c->m->opt.gravity[2];
}

void chp_set_contacts_enabled(ChpCtrl* c, int enabled) {
  if (enabled) {
    c->m->opt.disableflags &= ~mjDSBL_CONTACT;
  } else {
    c->m->opt.disableflags |= mjDSBL_CONTACT;
  }
}

void chp_set_timestep(ChpCtrl* c, double dt) {
  c->m->opt.timestep = dt;
}

double chp_get_timestep(ChpCtrl* c) {
  return (double)c->m->opt.timestep;
}

/* ---- Phase 5 balance / standing extensions ---- */

int chp_keyframe_id(ChpCtrl* c, const char* name) {
  return p_name2id(c->m, mjOBJ_KEY, name);
}

int chp_reset_keyframe(ChpCtrl* c, const char* name) {
  int id = p_name2id(c->m, mjOBJ_KEY, name);
  if (id < 0) {
    return 0;
  }
  p_resetDataKeyframe(c->m, c->d, id);
  p_forward(c->m, c->d);
  p_subtreeVel(c->m, c->d);
  return 1;
}

void chp_refresh(ChpCtrl* c) {
  p_forward(c->m, c->d);
  p_subtreeVel(c->m, c->d);
}

void chp_get_qfrc_bias(ChpCtrl* c, double* dst) {
  memcpy(dst, c->d->qfrc_bias, sizeof(double) * (size_t)c->m->nv);
}

void chp_set_applied(ChpCtrl* c, int dof, double value) {
  if (dof >= 0 && dof < c->m->nv) {
    c->d->qfrc_applied[dof] = value;
  }
}

void chp_clear_applied(ChpCtrl* c) {
  memset(c->d->qfrc_applied, 0, sizeof(double) * (size_t)c->m->nv);
}

double chp_total_mass(ChpCtrl* c) {
  double total = 0.0;
  for (int i = 0; i < c->m->nbody; i++) {
    total += (double)c->m->body_mass[i];
  }
  return total;
}

int chp_body_id(ChpCtrl* c, const char* name) {
  return p_name2id(c->m, mjOBJ_BODY, name);
}

const char* chp_body_name(ChpCtrl* c, int body) {
  const char* name = p_id2name(c->m, mjOBJ_BODY, body);
  return name != NULL ? name : "";
}

int chp_geom_id(ChpCtrl* c, const char* name) {
  return p_name2id(c->m, mjOBJ_GEOM, name);
}

const char* chp_geom_name(ChpCtrl* c, int geom) {
  const char* name = p_id2name(c->m, mjOBJ_GEOM, geom);
  return name != NULL ? name : "";
}

int chp_ngeom(ChpCtrl* c) {
  return c->m->ngeom;
}

int chp_geom_body(ChpCtrl* c, int geom) {
  if (geom < 0 || geom >= c->m->ngeom) {
    return -1;
  }
  return (int)c->m->geom_bodyid[geom];
}

int chp_geom_type(ChpCtrl* c, int geom) {
  if (geom < 0 || geom >= c->m->ngeom) {
    return -1;
  }
  return (int)c->m->geom_type[geom];
}

int chp_geom_aabb(ChpCtrl* c, int geom, double* out6) {
  if (geom < 0 || geom >= c->m->ngeom) {
    return 0;
  }
  for (int i = 0; i < 6; i++) {
    out6[i] = (double)c->m->geom_aabb[6 * geom + i];
  }
  return 1;
}

int chp_geom_pose(ChpCtrl* c, int geom, double* pos3, double* mat9) {
  if (geom < 0 || geom >= c->m->ngeom) {
    return 0;
  }
  for (int i = 0; i < 3; i++) {
    pos3[i] = (double)c->d->geom_xpos[3 * geom + i];
  }
  for (int i = 0; i < 9; i++) {
    mat9[i] = (double)c->d->geom_xmat[9 * geom + i];
  }
  return 1;
}

int chp_ncon(ChpCtrl* c) {
  return c->d->ncon;
}

int chp_contact(ChpCtrl* c, int index, int* geom1, int* geom2, double* pos3,
                double* dist, double* frame9) {
  if (index < 0 || index >= c->d->ncon) {
    return 0;
  }
  const mjContact* con = &c->d->contact[index];
  geom1[0] = (int)con->geom[0];
  geom2[0] = (int)con->geom[1];
  for (int i = 0; i < 3; i++) {
    pos3[i] = (double)con->pos[i];
  }
  dist[0] = (double)con->dist;
  for (int i = 0; i < 9; i++) {
    frame9[i] = (double)con->frame[i];
  }
  return 1;
}

int chp_contact_force(ChpCtrl* c, int index, double* f6) {
  if (index < 0 || index >= c->d->ncon) {
    return 0;
  }
  mjtNum force[6];
  p_contactForce(c->m, c->d, index, force);
  for (int i = 0; i < 6; i++) {
    f6[i] = (double)force[i];
  }
  return 1;
}

void chp_subtree_root(ChpCtrl* c, double* com3, double* vel3) {
  for (int i = 0; i < 3; i++) {
    com3[i] = (double)c->d->subtree_com[3 * 0 + i];
    vel3[i] = (double)c->d->subtree_linvel[3 * 0 + i];
  }
}

int chp_joint_anchor(ChpCtrl* c, int joint, double* out3) {
  if (joint < 0 || joint >= c->m->njnt) {
    return 0;
  }
  for (int i = 0; i < 3; i++) {
    out3[i] = (double)c->d->xanchor[3 * joint + i];
  }
  return 1;
}

int chp_body_cvel(ChpCtrl* c, int body, double* out6) {
  if (body < 0 || body >= c->m->nbody) {
    return 0;
  }
  for (int i = 0; i < 6; i++) {
    out6[i] = (double)c->d->cvel[6 * body + i];
  }
  return 1;
}
