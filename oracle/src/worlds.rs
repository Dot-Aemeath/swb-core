//! Differential rollout test on *publicly sampled* worlds. World construction
//! and serialization are outside the timed region for both implementations.
use super::*;
use swb_core::search::{determinize::{determinize, Belief}, eval::{heuristic,terminal_value}};

extern "C" {
    fn swb_init(p:*mut u64, count:usize, row:*const u64, size:usize)->u32;
    fn swb_act(p:*mut u64,count:usize,action:u64)->u32;
    fn swb_fixed_worlds(p:*const u64,count:usize,rows:*const u64,n:usize,h:u64,out:*mut f32,size:usize)->u32;
}
const W:usize=8;
const H:i64=3;

fn pick(env:&mut Env,rng:&mut Rng)->usize {
    let m=env.action_mask().unwrap();
    let n=m.iter().filter(|&&x|x).count();
    let skip=usize::from(n>1 && rng.below(20)!=0);
    let at=skip+rng.below(n-skip);
    m.iter().enumerate().filter(|(_,x)|**x).nth(at).unwrap().0
}

pub fn check(){
    let ids:Vec<i64>=include_str!("../../supported.json").lines()
        .filter_map(|l|l.trim().strip_prefix("\"id\": ")?.trim_end_matches(',').parse().ok()).collect();
    assert!(!ids.is_empty());
    let mut pools=HashMap::new();
    let mut init=Vec::new();
    let mut rng=Rng::new(791);
    for class in [1,2] {
        let mut pool:Vec<_>=ids.iter().map(|&id|bundle().card(id).unwrap())
            .filter(|c| c.is_collectible && (c.class_id==0 || c.class_id==class))
            .flat_map(|c|[c;3]).collect();
        rng.shuffle(&mut pool);
        let deck:Vec<_>=pool.iter().take(40).map(|c|c.card_id).collect();
        validate_constructed_deck(&deck,class).unwrap();
        init.extend(deck.iter().map(|&x|x as u64));
        pools.insert(class,pool);
    }
    let belief=Belief::Pool(pools);
    let deck=swb_core::deck::deck_from_ids(&init.iter().map(|&x|x as i64).collect::<Vec<_>>()).unwrap();
    init.extend([1,2,0]);
    let mut rust=0.;
    let mut blood=0.;
    let mut positions=0;
    let mut branches=0;
    let mut lane=vec![0u64;env!("LANE_BYTES").parse::<usize>().unwrap().div_ceil(8)];
    for seed in 1000..1012 {
        init[82]=seed;
        unsafe{checked(swb_init(lane.as_mut_ptr(),1,init.as_ptr(),init.len()))};
        let mut env=Env::new(deck[..40].to_vec(),1,deck[40..].to_vec(),2,seed);
        env.reset(seed).unwrap();
        let mut last=0;
        while !env.core.terminated(){
            let turn=env.core.turn();
            if turn>=5 && turn!=last && env.core.p(0).deck.len()<=40 && env.core.p(1).deck.len()<=40 && env.action_mask().unwrap().iter().filter(|&&x|x).count()>=2{
                last=turn;
                let me=env.decision_player();
                let mut worlds=Vec::new();
                let mut rows=[0u64;90*W];
                for row in rows.chunks_exact_mut(90){
                    let mut w=determinize(&env,me,&belief,&mut rng).unwrap();
                    for s in 0..2 {
                        for (j,c) in w.core.p(s).deck.iter().enumerate(){ row[40*s as usize+j]=c.card.card_id as u64; }
                    }
                    for (j,c) in w.core.p(1-me).hand.iter().enumerate(){ row[80+j]=c.definition.card_id as u64; }
                    row[89]=rng.next_u64();
                    w.core.rng.seed(row[89]);
                    worlds.push((w,row[89]));
                }
                let mut wanted=[0f32;112*W];
                let mut actual=[0f32;112*W];
                for phase in 0..2 {
                    let before=Instant::now();
                    if (positions+phase)%2==0 {
                        for (i,(world,sim_seed)) in worlds.iter_mut().enumerate() {
                            let mask=world.action_mask().unwrap();
                            for (a,&legal) in mask.iter().enumerate(){
                                if !legal {continue}
                                branches+=1;
                                let mut r=Rng::new(*sim_seed);
                                let (mut child,_)=world.fork_step(a).unwrap();
                                for _ in 0..96 {
                                    if child.core.terminated() || child.core.turn()>=turn+H {break}
                                    let next=pick(&mut child,&mut r);
                                    child.step(next).unwrap();
                                }
                                wanted[i*112+a]=terminal_value(&child.core,me,1000.)
                                    .unwrap_or_else(||heuristic(&child.core,me,&Default::default()));
                            }
                        }
                        rust+=before.elapsed().as_secs_f64();
                    }else{
                        unsafe{checked(swb_fixed_worlds(lane.as_ptr(),1,rows.as_ptr(),rows.len(),H as u64,actual.as_mut_ptr(),actual.len()))};
                        blood+=before.elapsed().as_secs_f64();
                    }
                }
                for (i,(a,b)) in wanted.iter().zip(&actual).enumerate() {
                    assert_eq!(a,b,"seed={seed} turn={turn} world={} action={}",i/112,i%112);
                }
                positions+=1;
            }
            let a=pick(&mut env,&mut rng);
            env.step(a).unwrap();
            unsafe{checked(swb_act(lane.as_mut_ptr(),1,a as u64))};
        }
    }
    assert!(positions>=50 && branches>1000);
    println!("fixed_worlds positions={positions} worlds={W} horizon={H} branches={branches} rust_s={rust:.6} blood_s={blood:.6} ratio={:.2}",rust/blood);
}
