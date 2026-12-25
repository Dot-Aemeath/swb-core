"""Formatting of the optional Blood replay stream, independent of rule dispatch."""

KINDS = ("_ turn_started turn_ended card_drawn card_added_to_hand card_burned "
         "card_played card_played follower_summoned follower_summoned spell_resolved "
         "extra_pp_activated extra_pp_used extra_pp_refunded extra_pp_refreshed "
         "attack_declared leader_healed drain_healed damage_applied barrier_consumed "
         "follower_destroyed follower_evolved follower_super_evolved game_ended "
         "shadows_gained mana_restored evolution_points_restored super_evolution_points_restored "
         "max_mana_changed card_fused amulet_entered amulet_activated amulet_destroyed card_banished "
         "card_discarded card_returned_to_deck card_returned_to_hand card_added_to_deck "
         "deck_replaced card_banished mana_spent_by_effect card_added_to_hand necromancy_activated leader_max_health_changed").split()


def decode(words, seq):
    for i in range(1, 1 + int(words[0]), 2):
        h, ids = int(words[i]), int(words[i+1])
        kind, seat = h & 255, (h >> 8) & 1
        turn, value, arg = (h >> 9) & 255, (h >> 17) & 65535, h >> 33
        card, target = ids & 0xffffffff, ids >> 32
        seq += 1
        row = dict(seq=seq, turn=turn, kind=KINDS[kind], seat=seat)
        if card:
            row["card_id"] = card
        row["card_public"] = kind not in (3,5,41)
        if kind == 5:
            row["cause"] = "hand_full" if arg else "overdraw"
        if kind in (6,7) and arg:
            prefix=("enhance","accelerate","crystallize")[value]
            row["mode"] = f"{prefix}_{arg}"
        elif kind == 6:
            row["mode"] = "normal"
        if kind in (8,9):
            row["cause"] = "play" if kind == 8 else "effect_summon"
        if kind in (15,18,19):
            row["target_seat"] = seat if kind in (18,19) and arg in (2,3) else 1-seat
            row["target_zone"] = "board" if target else "leader"
            if target:
                row["target_card_id"] = target
        if kind==29 and card!=target:
            row["result_card_id"]=target
        if kind in (9,30) and arg:
            row["cause"]={1:"earth_sigil_gain",3:"deck_summon",4:"summon_from_hand",
                5:"summon_from_graveyard",6:"copy_summon",7:"reanimate",8:"invocation",
                9:"transform",10:"destroyed_amulet_history",20:"hand_copy_summon",22:"exact_copy_summon"}[arg]
        if kind==35:
            row["card_public"]=bool(arg)
            row["cause"]="board" if arg else "hand"
        if kind==37:
            row["card_public"]=bool(arg)
        if kind==38:
            row["amount"]=value
        if kind==39:
            row.update(card_public=False,cause=("","hand","deck","banish_from_graveyard")[arg])
        if kind in (24,29,42):
            row["amount"] = value
        if kind in (16,17,25,26,27,28,40):
            row.update(amount=value, requested_amount=arg)
        if kind == 18:
            row.update(amount=value, cause=("combat","effect","ability","effect")[arg])
        if kind==32:
            row["cause"]={4:"effect_destroy",5:"countdown_expired",6:"earth_sigil_depleted"}[arg]
        if kind==33 and arg and arg!=3:
            row["cause"]=("","clue_merge","earth_sigil_merge","","banish_on_leave",
                          "return_to_hand","return_to_deck","effect_destroy","zero_health","combat")[arg]
        if kind == 20:
            row["cause"] = ("combat","effect_destroy","zero_health")[arg]
        if kind in (21,22):
            row["cause"] = ("ep","sep","effect")[arg]
        if kind==43:
            row['amount']=value-65536 if value>=32768 else value
        if kind == 23:
            row["target_seat"] = value
        yield row
